//! Seek-preview thumbnails.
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
use crate::mpv::{EndFileReason, Mpv, MpvEvent, MpvLib};
use crate::util::file_key;

/// Width/granularity of a cached thumbnail in seconds.
pub const BUCKET_SECS: u64 = 5;
const JOB_TIMEOUT: Duration = Duration::from_secs(15);
const WAIT_TIMEOUT: Duration = Duration::from_secs(30);
static INSTANCE: AtomicU64 = AtomicU64::new(0);

struct Job {
    path: PathBuf,
    out: PathBuf,
    start: u64,
    tx: Sender<Result<PathBuf>>,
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

/// Produces and caches JPEG thumbnails.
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
        let key = file_key(path)?;
        let out = self.cache_dir.join(&key).join(format!("{start:08}.jpg"));
        if out.is_file() {
            return Ok(out);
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
            q.jobs.push_back(Job { path: path.to_path_buf(), out, start, tx });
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

fn worker_loop(inner: &Inner, mpv: &Mpv, work: &Path) {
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
        let result = produce(inner, mpv, work, &job);
        let _ = job.tx.send(result);
    }
}

fn produce(inner: &Inner, mpv: &Mpv, work: &Path, job: &Job) -> Result<PathBuf> {
    if job.out.is_file() {
        return Ok(job.out.clone());
    }
    clear_frames(work);
    let path = job.path.to_str().ok_or_else(|| CoreError::InvalidArgument("path is not valid UTF-8".into()))?;
    mpv.command(&["loadfile", path, "replace", "-1", &format!("start={}", job.start)])?;
    let began = Instant::now();
    loop {
        match mpv.wait_event(Duration::from_millis(100)) {
            MpvEvent::EndFile { reason: EndFileReason::Error, error } => {
                return Err(CoreError::Io(format!("cannot decode file: {}", error.unwrap_or_default())));
            }
            MpvEvent::EndFile { .. } => break,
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
        return Err(CoreError::Io(format!("no frame produced at {}s", job.start)));
    };
    if let Some(dir) = job.out.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::rename(&frame, &job.out)?;
    Ok(job.out.clone())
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
}
