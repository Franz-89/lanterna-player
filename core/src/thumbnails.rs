//! Seek-preview thumbnails and embedded cover art.
//!
//! A second, headless libmpv instance (`vo=image`, JPEG output, `frames=1`) is driven from one
//! worker thread. For every request it plays a single frame starting at the wanted time
//! (`loadfile ... start=<secs>`); the VO writes `00000001.jpg` into a private work directory
//! and that file is then moved to its cache name. This works with the libmpv build in
//! `vendor/libmpv` (about 0.15-0.5 s per thumbnail, keyframe-accurate because of `hr-seek=no`).
//! `CoreError::Unsupported` is returned only if the build lacks the image VO.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::error::{CoreError, Result};
use crate::formats::MediaKind;
use crate::dji;
use crate::insta360::{self, Layout, TrailerInfo};
use crate::insta360_open::mpv_quote;
use crate::projection::{DualFisheye, FisheyeLens};
use crate::mpv::{EndFileReason, Mpv, MpvEvent, MpvLib};
use crate::player::{media_kind_from_tracks, parse_tracks};
use crate::tracks::TrackKind;
use crate::util::file_key;

/// Width/granularity of a cached thumbnail in seconds.
pub const BUCKET_SECS: u64 = 5;
const JOB_TIMEOUT: Duration = Duration::from_secs(15);
const WAIT_TIMEOUT: Duration = Duration::from_secs(30);
const HOOK_PRELOADED: &str = "on_preloaded";
static INSTANCE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy)]
enum Request {
    Thumbnail(u64),
    CoverArt,
}

struct Job {
    path: PathBuf,
    out: PathBuf,
    request: Request,
    tx: Sender<Result<Option<PathBuf>>>,
}

struct Queue {
    jobs: VecDeque<Job>,
    stop: bool,
}

struct Inner {
    queue: Mutex<Queue>,
    cv: Condvar,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Produces and caches JPEG thumbnails and embedded cover art.
pub struct ThumbnailGenerator {
    cache_dir: PathBuf,
    inner: Arc<Inner>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl ThumbnailGenerator {
    pub fn new(lib: Arc<MpvLib>, cache_dir: &Path) -> Result<ThumbnailGenerator> {
        std::fs::create_dir_all(cache_dir)?;
        let work = cache_dir.join(format!(".work-{}-{}", std::process::id(), INSTANCE.fetch_add(1, Ordering::SeqCst)));
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work)?;
        let opt = |k: &str, v: &str| (k.to_string(), v.to_string());
        let options = vec![
            opt("vo", "image"),
            opt("vo-image-format", "jpg"),
            opt("vo-image-jpeg-quality", "80"),
            opt("vo-image-outdir", &work.to_string_lossy()),
            opt("ao", "null"),
            opt("hr-seek", "no"),
            opt("vf", "scale=320:-2"),
            opt("frames", "1"),
            opt("hwdec", "no"),
            opt("keep-open", "no"),
            opt("idle", "yes"),
            opt("terminal", "no"),
            opt("config", "no"),
            opt("sub", "no"),
            opt("audio", "no"),
        ];
        let mpv = Mpv::new(lib, &options).map_err(|e| match e {
            CoreError::Mpv { message, .. } if message.contains("vo") => {
                CoreError::Unsupported(format!("image video output unavailable: {message}"))
            }
            other => other,
        })?;
        mpv.hook_add(HOOK_PRELOADED, 1)?;
        let inner = Arc::new(Inner { queue: Mutex::new(Queue { jobs: VecDeque::new(), stop: false }), cv: Condvar::new() });
        let worker = Arc::clone(&inner);
        let handle = std::thread::Builder::new()
            .name("lanterna-thumbs".into())
            .spawn(move || {
                worker_loop(&worker, &mpv, &work);
                drop(mpv);
                let _ = std::fs::remove_dir_all(&work);
            })
            .map_err(|e| CoreError::Io(e.to_string()))?;
        Ok(ThumbnailGenerator { cache_dir: cache_dir.to_path_buf(), inner, thread: Mutex::new(Some(handle)) })
    }

    /// Path of the cached JPEG for `path` at `secs` (5 s buckets), producing it when missing.
    /// Blocks until done. A newer request for the same file cancels older queued ones, which
    /// then return [`CoreError::Cancelled`].
    pub fn thumbnail_at(&self, path: &Path, secs: f64) -> Result<PathBuf> {
        if !secs.is_finite() || secs < 0.0 {
            return Err(CoreError::InvalidArgument(format!("invalid time: {secs}")));
        }
        let start = (secs as u64 / BUCKET_SECS) * BUCKET_SECS;
        self.request(path, Request::Thumbnail(start))?
            .ok_or_else(|| CoreError::Io(format!("no frame produced at {start}s")))
    }

    /// Returns a cached JPEG from an embedded cover or the path to a sibling cover image.
    /// Returns `None` for video files and for audio files without a cover. Shares the thumbnail
    /// worker and its cancellation rules.
    pub fn cover_art(&self, path: &Path) -> Result<Option<PathBuf>> {
        self.request(path, Request::CoverArt)
    }

    fn request(&self, path: &Path, request: Request) -> Result<Option<PathBuf>> {
        let key = file_key(path)?;
        let name = match request {
            Request::Thumbnail(start) => format!("{start:08}{}.jpg", thumbnail_version_tag(path)),
            Request::CoverArt => "cover.jpg".to_string(),
        };
        let out = self.cache_dir.join(key).join(name);
        if out.is_file() {
            return Ok(Some(out));
        }
        let (tx, rx) = channel();
        {
            let mut q = lock(&self.inner.queue);
            if q.stop {
                return Err(CoreError::Shutdown);
            }
            let mut kept = VecDeque::new();
            for job in q.jobs.drain(..) {
                if job.path == path {
                    let _ = job.tx.send(Err(CoreError::Cancelled));
                } else {
                    kept.push_back(job);
                }
            }
            q.jobs = kept;
            q.jobs.push_back(Job { path: path.to_path_buf(), out, request, tx });
        }
        self.inner.cv.notify_one();
        match rx.recv_timeout(WAIT_TIMEOUT) {
            Ok(r) => r,
            Err(_) => Err(CoreError::Io("thumbnail request timed out".into())),
        }
    }

    /// Stops the worker; queued requests fail with `Cancelled`. Safe to call repeatedly.
    pub fn shutdown(&self) {
        {
            let mut q = lock(&self.inner.queue);
            q.stop = true;
            for job in q.jobs.drain(..) {
                let _ = job.tx.send(Err(CoreError::Cancelled));
            }
        }
        self.inner.cv.notify_all();
        if let Some(h) = lock(&self.thread).take() {
            let _ = h.join();
        }
    }
}

impl Drop for ThumbnailGenerator {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Cache-name suffix that keeps thumbnails made before the Insta360 crop (raw circles) from being served:
/// bump the number whenever the Insta360 filter changes. Other files keep their plain names. `.osv` files
/// (DJI) have their own number: their thumbnail used to show the back lens, and the Osmo 360 II's
/// calibration (front lens on track 0) was not read.
fn thumbnail_version_tag(path: &Path) -> &'static str {
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("osv")) {
        "-osvv3"
    } else if insta360::is_insta360_name(path) {
        "-i360v1"
    } else {
        ""
    }
}

fn worker_loop(inner: &Inner, mpv: &Mpv, work: &Path) {
    // The Insta360 filter of the file of the last request, so scrubbing one file reads its trailer once.
    let mut filters: Option<(PathBuf, Option<String>)> = None;
    loop {
        let job = {
            let mut q = lock(&inner.queue);
            loop {
                if q.stop {
                    return;
                }
                if let Some(j) = q.jobs.pop_front() {
                    break j;
                }
                q = inner.cv.wait(q).unwrap_or_else(|e| e.into_inner());
            }
        };
        let result = produce(inner, mpv, work, &job, &mut filters);
        let _ = job.tx.send(result);
    }
}

fn produce(inner: &Inner, mpv: &Mpv, work: &Path, job: &Job, filters: &mut Option<(PathBuf, Option<String>)>) -> Result<Option<PathBuf>> {
    if job.out.is_file() {
        return Ok(Some(job.out.clone()));
    }
    clear_frames(work);
    let path = job.path.to_str().ok_or_else(|| CoreError::InvalidArgument("path is not valid UTF-8".into()))?;
    let options = match job.request {
        Request::Thumbnail(start) => match cached_filter(filters, &job.path) {
            Some(filter) => format!("start={start},{filter}"),
            None => format!("start={start}"),
        },
        // mpv keeps still images on screen after rendering the frame unless their duration is set.
        Request::CoverArt => "vid=no,cover-art-auto=no,audio-display=embedded-first,image-display-duration=0.1".to_string(),
    };
    mpv.command(&["loadfile", path, "replace", "-1", &options])?;
    let began = Instant::now();
    let mut started = false;
    let mut cover = None;
    loop {
        match mpv.wait_event(Duration::from_millis(100)) {
            MpvEvent::StartFile => started = true,
            MpvEvent::Hook { id, .. } => {
                if started && matches!(job.request, Request::CoverArt) {
                    cover = Some(select_cover(mpv));
                }
                mpv.hook_continue(id)?;
            }
            MpvEvent::EndFile { reason, error } if started => {
                // In both cases with no cover to decode, mpv ends with all tracks disabled.
                match cover.transpose()? {
                    Some(CoverSource::Video) => return Ok(None),
                    Some(CoverSource::Folder) => return Ok(folder_cover(&job.path)),
                    Some(CoverSource::Embedded) => {}
                    None if reason == EndFileReason::Error => {
                        return Err(CoreError::Io(format!("cannot decode file: {}", error.unwrap_or_default())));
                    }
                    None => {}
                }
                break;
            }
            MpvEvent::Shutdown => return Err(CoreError::Shutdown),
            _ => {}
        }
        if lock(&inner.queue).stop {
            stop_and_drain(mpv);
            return Err(CoreError::Cancelled);
        }
        if began.elapsed() > JOB_TIMEOUT {
            stop_and_drain(mpv);
            return Err(CoreError::Io("thumbnail generation timed out".into()));
        }
    }
    let Some(frame) = find_frame(work) else {
        return match job.request {
            Request::Thumbnail(_) => Ok(None),
            Request::CoverArt => Ok(folder_cover(&job.path)),
        };
    };
    if let Some(dir) = job.out.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::rename(&frame, &job.out)?;
    Ok(Some(job.out.clone()))
}

/// Fraction of a lens circle's diameter that a thumbnail shows (the middle, where distortion is lowest).
const FISHEYE_CROP: f64 = 0.6;

fn cached_filter(cache: &mut Option<(PathBuf, Option<String>)>, path: &Path) -> Option<String> {
    if let Some((cached, filter)) = cache
        && cached == path
    {
        return filter.clone();
    }
    let filter = insta360_filter(path);
    *cache = Some((path.to_path_buf(), filter.clone()));
    filter
}

/// The file-local mpv options of a thumbnail of an Insta360 file: a `vf` with a 16:9 piece from the middle
/// of the front lens's circle (lens 1, the left half of an LRV preview), turned upright. For a file with
/// a track per lens the front lens is the one whose yaw is nearest 0, which is lens 1 for Insta360 and
/// the second track for the DJI Osmo 360 (the first for the Osmo 360 II, whose master lens is on track 0):
/// then `vid` selects that track too. `None` for other files and
/// for anything unreadable, which then keep the default `scale` only.
fn insta360_filter(path: &Path) -> Option<String> {
    if !insta360::is_insta360_name(path) {
        return None;
    }
    let info = insta360::inspect(path)?;
    let track = info.video_tracks.first()?;
    let lenses = match info.trailer {
        Some(TrailerInfo { model, calibration: Some(cal), .. }) => DualFisheye::from_calibration(model.as_deref(), &cal),
        _ => dji::read_calibration(path).map_or_else(|| DualFisheye::nominal(200.0), |c| DualFisheye::from_dji(&c)),
    };
    // A `_10_` file shows lens 2 on its own; a file with a track per lens shows the front lens; everything
    // else starts with lens 1.
    let lens = match info.layout {
        Layout::PairOfFiles { .. } => usize::from(insta360::is_second_lens_file(path)),
        Layout::TwoTracks => front_lens(&lenses),
        Layout::SideBySide => 0,
    };
    let one_lens = info.layout != Layout::SideBySide;
    let vf = fisheye_crop_filter(&lenses.lenses[lens], lens == 1, one_lens, track.width, track.height)?;
    let vid = if info.layout == Layout::TwoTracks && lens == 1 { "vid=2," } else { "" };
    Some(format!("{vid}vf={}", mpv_quote(&vf)))
}

/// The lens that looks forward: the one whose yaw is nearest 0 (the first on a tie).
fn front_lens(lenses: &DualFisheye) -> usize {
    let off = |l: &FisheyeLens| (l.yaw + 180.0).rem_euclid(360.0) - 180.0;
    usize::from(off(&lenses.lenses[1]).abs() < off(&lenses.lenses[0]).abs())
}

/// The crop, turn and scale for the circle of `lens` in a `frame_w` x `frame_h` picture. The lens centre
/// is normalised over a side-by-side frame, so for a picture holding one lens (`one_lens`: a pair file or
/// a track) it is mapped back to that lens's own half first. The picture is turned by the multiple of 90
/// degrees nearest to the lens roll (the only turns that keep it a plain crop).
fn fisheye_crop_filter(lens: &FisheyeLens, second: bool, one_lens: bool, frame_w: u32, frame_h: u32) -> Option<String> {
    let (fw, fh) = (f64::from(frame_w), f64::from(frame_h));
    let u = if one_lens { (lens.u - if second { 0.5 } else { 0.0 }) * 2.0 } else { lens.u };
    let (cx, cy, r) = (u * fw, lens.v * fh, lens.radius * fh);
    if !(cx.is_finite() && cy.is_finite() && r.is_finite()) || r < 8.0 {
        return None;
    }
    let turns = ((lens.roll / 90.0).round() as i32).rem_euclid(4);
    // A multiple of 32 wide, so the 16:9 height is a whole even number.
    let out_w = ((FISHEYE_CROP * 2.0 * r) / 32.0).floor().max(1.0) * 32.0;
    let out_h = out_w / 16.0 * 9.0;
    // The crop is made before the turn, so a quarter turn swaps its sides.
    let (w, h) = if turns % 2 == 1 { (out_h, out_w) } else { (out_w, out_h) };
    let (w, h) = (w.min(fw), h.min(fh));
    let x = ((cx - w / 2.0).round()).clamp(0.0, fw - w);
    let y = ((cy - h / 2.0).round()).clamp(0.0, fh - h);
    let turn = match turns {
        1 => ",transpose=1",
        2 => ",hflip,vflip",
        3 => ",transpose=2",
        _ => "",
    };
    Some(format!("crop={w}:{h}:{x}:{y}{turn},scale=320:-2"))
}

enum CoverSource {
    Video,
    Folder,
    Embedded,
}

fn select_cover(mpv: &Mpv) -> Result<CoverSource> {
    let tracks = parse_tracks(&mpv.get_property_node("track-list")?);
    if media_kind_from_tracks(&tracks) == MediaKind::Video {
        return Ok(CoverSource::Video);
    }
    if let Some(track) = tracks.iter().find(|t| t.kind == TrackKind::Video && t.albumart && !t.external) {
        mpv.set_property_string("file-local-options/vid", &track.id.to_string())?;
        return Ok(CoverSource::Embedded);
    }
    Ok(CoverSource::Folder)
}

fn folder_cover(path: &Path) -> Option<PathBuf> {
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let stems = ["cover", "folder", "front", "albumart"];
    let extensions = ["jpg", "jpeg", "png"];
    std::fs::read_dir(dir).ok()?
        .filter_map(|entry| {
            let candidate = entry.ok()?.path();
            let stem = candidate.file_stem()?.to_str()?;
            let extension = candidate.extension()?.to_str()?;
            let priority = stems.iter().position(|name| stem.eq_ignore_ascii_case(name))?;
            (extensions.iter().any(|name| extension.eq_ignore_ascii_case(name)) && candidate.is_file())
                .then_some((priority, candidate))
        })
        .min()
        .map(|(_, path)| path)
}

/// Stops the current file and waits (up to 2 s) for its `EndFile`, so a late end-of-file
/// event or frame of the abandoned file cannot leak into the next job.
fn stop_and_drain(mpv: &Mpv) {
    let _ = mpv.command(&["stop"]);
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(2) {
        match mpv.wait_event(Duration::from_millis(100)) {
            MpvEvent::EndFile { .. } | MpvEvent::Shutdown => break,
            _ => {}
        }
    }
}

/// Removes leftover frames from the work directory before a job.
fn clear_frames(work: &Path) {
    if let Ok(entries) = std::fs::read_dir(work) {
        for entry in entries.flatten() {
            if is_jpeg(&entry.path()) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

/// The frame `vo=image` wrote for the current job. Its file name is not fixed: some mpv
/// versions (0.41) keep counting across files in one instance (`00000002.jpg` for the
/// second job), others restart at `00000001.jpg`. The directory is cleared before each job,
/// so normally one JPEG is present; if several are, the highest-numbered (newest) wins.
fn find_frame(work: &Path) -> Option<PathBuf> {
    std::fs::read_dir(work)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| is_jpeg(p) && p.is_file())
        .max_by(|a, b| a.file_name().cmp(&b.file_name()))
}

fn is_jpeg(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("jpg"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_frame_accepts_any_frame_number_and_clear_removes_old_frames() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("00000001.jpg");
        std::fs::write(&old, b"old").unwrap();
        std::fs::write(dir.path().join("notes.txt"), b"keep").unwrap();
        clear_frames(dir.path());
        assert!(!old.exists());
        assert!(dir.path().join("notes.txt").exists());
        assert_eq!(find_frame(dir.path()), None);

        let second = dir.path().join("00000002.jpg");
        std::fs::write(&second, b"frame").unwrap();
        assert_eq!(find_frame(dir.path()), Some(second.clone()));

        std::fs::write(dir.path().join("00000001.jpg"), b"older").unwrap();
        assert_eq!(find_frame(dir.path()), Some(second));
    }

    fn lens(u: f64, v: f64, radius: f64, roll: f64) -> FisheyeLens {
        FisheyeLens { u, v, radius, yaw: 0.0, pitch: 0.0, roll, half_fov: 95.0, k: [0.0; 5] }
    }

    #[test]
    fn an_upright_lens_gives_a_16_9_crop_of_60_percent_of_the_circle() {
        // Circle of radius 500 in a 1000 x 1000 picture: 576 wide (a multiple of 32 below 600), 324 high.
        let f = fisheye_crop_filter(&lens(0.25, 0.5, 0.5, 0.0), false, true, 1000, 1000);
        assert_eq!(f.as_deref(), Some("crop=576:324:212:338,scale=320:-2"));
        // The second lens of a pair file sits in its own picture at the same place.
        let g = fisheye_crop_filter(&lens(0.75, 0.5, 0.5, 0.0), true, true, 1000, 1000);
        assert_eq!(g, f);
    }

    #[test]
    fn the_crop_of_a_side_by_side_preview_stays_in_the_left_half() {
        let f = fisheye_crop_filter(&lens(0.25, 0.5, 0.475, 0.0), false, false, 736, 368).unwrap();
        // Centre x = 0.25 * 736 = 184, radius = 0.475 * 368 = 174.8: 192 x 108 around (184, 184).
        assert_eq!(f, "crop=192:108:88:130,scale=320:-2");
    }

    #[test]
    fn a_turned_lens_is_cropped_sideways_and_turned_back() {
        let crop = |roll| fisheye_crop_filter(&lens(0.25, 0.5, 0.5, roll), false, true, 1000, 1000).unwrap();
        assert_eq!(crop(91.9), "crop=324:576:338:212,transpose=1,scale=320:-2");
        assert_eq!(crop(-90.2), "crop=324:576:338:212,transpose=2,scale=320:-2");
        assert_eq!(crop(179.4), "crop=576:324:212:338,hflip,vflip,scale=320:-2");
        assert_eq!(crop(-179.3), "crop=576:324:212:338,hflip,vflip,scale=320:-2");
        assert_eq!(crop(44.0), "crop=576:324:212:338,scale=320:-2");
    }

    #[test]
    fn a_crop_never_leaves_the_picture_and_nonsense_gives_no_filter() {
        let f = fisheye_crop_filter(&lens(0.04, 0.5, 0.7, 0.0), false, true, 400, 400).unwrap();
        // Centre x = 0.04 * 400 = 16 with radius 280: the crop is pushed back inside the 400 x 400 picture.
        assert!(f.starts_with("crop=320:180:0:110,"), "{f}");
        assert_eq!(fisheye_crop_filter(&lens(0.25, 0.5, 0.5, 0.0), false, true, 10, 10), None);
        assert_eq!(fisheye_crop_filter(&lens(f64::NAN, 0.5, 0.5, 0.0), false, true, 1000, 1000), None);
    }

    #[test]
    fn only_insta360_thumbnails_get_a_versioned_cache_name() {
        assert_eq!(thumbnail_version_tag(Path::new("a/VID_1_00_001.insv")), "-i360v1");
        assert_eq!(thumbnail_version_tag(Path::new("a/LRV_1_11_001.LRV")), "-i360v1");
        assert_eq!(thumbnail_version_tag(Path::new("a/movie.mp4")), "");
        assert_eq!(thumbnail_version_tag(Path::new("a/CAM_1_0003_D.OSV")), "-osvv3");
    }

    #[test]
    fn the_filter_is_computed_once_per_file() {
        let mut cache = Some((PathBuf::from("a.insv"), Some("kept".to_string())));
        assert_eq!(cached_filter(&mut cache, Path::new("a.insv")).as_deref(), Some("kept"));
        // Another file replaces the remembered one.
        assert_eq!(cached_filter(&mut cache, Path::new("b.mp4")), None);
        assert_eq!(cache, Some((PathBuf::from("b.mp4"), None)));
    }

    #[test]
    fn the_front_lens_is_the_one_looking_nearest_to_yaw_0() {
        let mut g = DualFisheye::nominal(200.0);
        assert_eq!(front_lens(&g), 0);
        g.lenses[0].yaw = -179.56;
        g.lenses[1].yaw = 0.52;
        assert_eq!(front_lens(&g), 1);
        g.lenses[0].yaw = 181.0;
        g.lenses[1].yaw = 3.0;
        assert_eq!(front_lens(&g), 1);
        g.lenses[0].yaw = 359.0;
        assert_eq!(front_lens(&g), 0);
    }

    #[test]
    fn a_real_osmo_360_thumbnail_crops_the_front_lens_from_its_own_track() {
        let dir = std::env::var_os("LANTERNA_CAMPIONI").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\WebDev\campioni-360"));
        let p = dir.join("dji-osmo360/CAM_20250715191201_0003_D.OSV");
        if !p.is_file() {
            println!("SKIPPED: {} not found", p.display());
            return;
        }
        let f = insta360_filter(&p).expect("filter");
        // Track 1 (vid 2) holds the front lens; its circle is centred near (1911, 1916) of 3840 x 3840.
        assert!(f.starts_with("vid=2,vf="), "{f}");
        assert!(f.contains("crop="), "{f}");
        let sample = Path::new("../samples/insta360/CAM_20990101000000_0001_D.OSV");
        if let Some(f) = insta360_filter(sample) {
            // No calibration: the nominal lens 1 (track 0), as before.
            assert!(!f.starts_with("vid="), "{f}");
        }
    }

    #[test]
    fn a_real_osmo_360_ii_thumbnail_crops_the_front_lens_from_the_first_track() {
        let dir = std::env::var_os("LANTERNA_CAMPIONI").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\WebDev\campioni-360"));
        let p = dir.join("dji-osmo360-ii/CAM_20260822131942_0016_D_1.osv");
        if !p.is_file() {
            println!("SKIPPED: {} not found", p.display());
            return;
        }
        // Track 0 holds the front lens, which is lens 1: no `vid`, the player's default first track.
        let f = insta360_filter(&p).expect("filter");
        assert!(f.starts_with("vf="), "{f}");
        assert!(f.contains("crop="), "{f}");
    }

    #[test]
    fn other_files_get_no_filter() {
        assert_eq!(insta360_filter(Path::new("movie.mp4")), None);
        assert_eq!(insta360_filter(Path::new("Z:/missing/VID_1_00_001.insv")), None);
    }
}
