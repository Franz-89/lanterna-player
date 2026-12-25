//! Seek previews and audio covers: a worker thread owns the core `ThumbnailGenerator` (a second,
//! headless mpv), decodes its images with WIC and hands premultiplied BGRA pixels to the UI.
//!
//! Only the newest request matters: a request replaces the pending one, and results of requests
//! made obsolete by [`ThumbWorker::cancel`] are dropped instead of being posted.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use lanterna_core::cast::http::remote::RemoteThumbnail;
use lanterna_core::common::latest::Latest;
use lanterna_core::engine::mpv::MpvLib;
use lanterna_core::media::formats::playback_kind_of_path;
use lanterna_core::media::profile::Artwork;
use lanterna_core::{MediaProfile, ThumbnailGenerator};
use lanterna_kit::platform::com::Apartment;
use windows::Win32::Foundation::{E_INVALIDARG, GENERIC_READ, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand, WICRect,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use std::os::windows::ffi::OsStrExt;
use windows::core::PCWSTR;

pub enum ThumbRequest {
    Frame { path: PathBuf, secs: f64 },
    Cover(PathBuf),
    Recent(Vec<(PathBuf, f64)>),
}

/// Premultiplied BGRA, ready for Direct2D.
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

pub struct CoverArt {
    pub path: PathBuf,
    pub image: Image,
}

pub enum ThumbResult {
    Frame {
        secs: f64,
        image: Image,
    },
    Cover(CoverArt),
    /// Images by file and the position they show, produced one at a time.
    Recent(Vec<(PathBuf, f64, Image)>),
}

/// The picture of a file for the system media controls: `generation` names the request, so a result
/// of an older one is dropped by whoever reads it.
struct ArtJob {
    generation: u64,
    path: PathBuf,
    secs: f64,
}

struct Slot {
    request: Latest<ThumbRequest>,
    remote: Option<(PathBuf, Option<f64>, RemoteThumbnail)>,
    art: Option<ArtJob>,
    art_result: Option<(u64, PathBuf)>,
    result: Option<ThumbResult>,
    stop: bool,
}

struct Shared {
    slot: Mutex<Slot>,
    cv: Condvar,
    failed: AtomicBool,
}

fn lock(m: &Mutex<Slot>) -> MutexGuard<'_, Slot> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct ThumbWorker {
    shared: Arc<Shared>,
}

impl ThumbWorker {
    /// Starts the worker; `message` is posted to `hwnd` whenever a new image is ready.
    pub fn spawn(libmpv: PathBuf, cache_dir: PathBuf, hwnd: HWND, message: u32) -> ThumbWorker {
        let shared = Arc::new(Shared {
            slot: Mutex::new(Slot {
                request: Latest::default(),
                remote: None,
                art: None,
                art_result: None,
                result: None,
                stop: false,
            }),
            cv: Condvar::new(),
            failed: AtomicBool::new(false),
        });
        let worker = Arc::clone(&shared);
        let hwnd_raw = hwnd.0 as isize;
        let spawned = std::thread::Builder::new()
            .name("lanterna-thumbs".into())
            .spawn(move || {
                run(&worker, &libmpv, &cache_dir, hwnd_raw, message);
            });
        if let Err(e) = spawned {
            log::warn!("cannot start the thumbnail thread: {e}");
            shared.failed.store(true, Ordering::SeqCst);
        }
        ThumbWorker { shared }
    }

    /// True if the worker or the thumbnail generator could not start.
    pub fn unavailable(&self) -> bool {
        self.shared.failed.load(Ordering::SeqCst)
    }

    pub fn request(&self, req: ThumbRequest) {
        let mut slot = lock(&self.shared.slot);
        slot.request.put(req);
        self.shared.cv.notify_one();
    }

    pub fn request_remote(&self, path: PathBuf, secs: Option<f64>, target: RemoteThumbnail) {
        lock(&self.shared.slot).remote = Some((path, secs, target));
        self.shared.cv.notify_one();
    }

    /// Asks for a frame of `path` at `secs` for the system media controls. Only the newest of these counts,
    /// and it does not replace a seek preview or a cover request.
    pub fn request_art(&self, generation: u64, path: PathBuf, secs: f64) {
        let mut slot = lock(&self.shared.slot);
        slot.art = Some(ArtJob {
            generation,
            path,
            secs,
        });
        slot.art_result = None;
        self.shared.cv.notify_one();
    }

    /// The picture file of the last [`ThumbWorker::request_art`] that finished, with its generation.
    pub fn take_art(&self) -> Option<(u64, PathBuf)> {
        lock(&self.shared.slot).art_result.take()
    }

    /// Forgets pending work and the result of any request in flight.
    pub fn cancel(&self) {
        let mut s = lock(&self.shared.slot);
        s.request.cancel();
        s.result = None;
    }

    pub fn take_result(&self) -> Option<ThumbResult> {
        lock(&self.shared.slot).result.take()
    }
}

impl Drop for ThumbWorker {
    fn drop(&mut self) {
        lock(&self.shared.slot).stop = true;
        self.shared.cv.notify_all();
    }
}

fn run(shared: &Shared, libmpv: &Path, cache_dir: &Path, hwnd_raw: isize, message: u32) {
    // COM is initialised and uninitialised on this thread only.
    let apartment = Apartment::enter_best_effort(COINIT_MULTITHREADED);
    let mut generator: Option<ThumbnailGenerator> = None;
    loop {
        // The generator starts its mpv with the first job that needs it: a failure shows after a job.
        if generator
            .as_ref()
            .is_some_and(ThumbnailGenerator::unavailable)
        {
            shared.failed.store(true, Ordering::SeqCst);
        }
        let (gen_id, request, remote, art) = {
            let mut s = lock(&shared.slot);
            loop {
                if s.stop {
                    drop(s);
                    drop(apartment);
                    return;
                }
                if let Some(r) = s.request.take() {
                    break (r.0, Some(r.1), None, None);
                }
                if let Some(remote) = s.remote.take() {
                    break (s.request.generation(), None, Some(remote), None);
                }
                if let Some(art) = s.art.take() {
                    break (s.request.generation(), None, None, Some(art));
                }
                s = shared.cv.wait(s).unwrap_or_else(|e| e.into_inner());
            }
        };
        if generator.is_none() {
            generator = MpvLib::load(libmpv)
                .and_then(|lib| ThumbnailGenerator::new(lib, cache_dir))
                .map_err(|e| log::warn!("thumbnails unavailable: {e}"))
                .ok();
            if generator.is_none() {
                shared.failed.store(true, Ordering::SeqCst);
                continue;
            }
        }
        let Some(g) = generator.as_ref() else {
            continue;
        };
        if let Some((path, secs, target)) = remote
            && target.is_current()
        {
            let image = match secs {
                Some(secs) => g.thumbnail_at(&path, secs).map(Some),
                None => g.cover_art(&path),
            };
            if let Ok(Some(image)) = image {
                let _ = target.load(&image);
            }
        }
        let post_message = || {
            // SAFETY: posting to a window handle; a stale handle only makes the call fail.
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(hwnd_raw as *mut _)),
                    message,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        };
        if let Some(job) = art {
            // The file the generator caches stays in the thumbnail folder, which tidies itself.
            if let Ok(picture) = g.thumbnail_at(&job.path, job.secs) {
                let picture = std::path::absolute(&picture).unwrap_or(picture);
                let mut slot = lock(&shared.slot);
                let newest = slot.art.is_none();
                if !slot.stop && newest {
                    slot.art_result = Some((job.generation, picture));
                    drop(slot);
                    post_message();
                }
            }
            continue;
        }
        let Some(req) = request else { continue };
        let post = |result: ThumbResult| {
            let mut slot = lock(&shared.slot);
            if slot.stop || !slot.request.is_current(gen_id) {
                return false;
            }
            match (&mut slot.result, result) {
                // Rows arrive one by one: keep what the UI has not taken yet.
                (Some(ThumbResult::Recent(old)), ThumbResult::Recent(new)) => old.extend(new),
                (slot_result, result) => *slot_result = Some(result),
            }
            drop(slot);
            post_message();
            true
        };
        if let ThumbRequest::Recent(files) = req {
            // One file at a time, so a cancelled request stops after the frame in progress.
            for (path, position) in files {
                {
                    let slot = lock(&shared.slot);
                    if slot.stop || !slot.request.is_current(gen_id) {
                        break;
                    }
                }
                if let Some(image) = recent_image(g, &path, position) {
                    post(ThumbResult::Recent(vec![(path, position, image)]));
                }
            }
            continue;
        }
        match produce(g, req) {
            Ok(Some(result)) => {
                post(result);
            }
            Ok(None) => {}
            Err(e) => log::debug!("thumbnail or cover request failed: {e}"),
        }
    }
}

fn recent_image(generator: &ThumbnailGenerator, path: &Path, position: f64) -> Option<Image> {
    let profile = MediaProfile::for_kind(playback_kind_of_path(path));
    let cover = profile.artwork == Artwork::Cover;
    let thumbnail = if cover {
        generator.cover_art(path).ok().flatten()
    } else {
        generator.thumbnail_at(path, position).ok()
    }?;
    decode(&thumbnail, cover).ok()
}

fn produce(
    generator: &ThumbnailGenerator,
    req: ThumbRequest,
) -> Result<Option<ThumbResult>, String> {
    let result = match req {
        ThumbRequest::Frame { path, secs } => {
            let path = generator
                .thumbnail_at(&path, secs)
                .map_err(|e| e.to_string())?;
            let image = decode(&path, false).map_err(|e| e.to_string())?;
            ThumbResult::Frame { secs, image }
        }
        ThumbRequest::Cover(path) => {
            let Some(path) = generator.cover_art(&path).map_err(|e| e.to_string())? else {
                return Ok(None);
            };
            let path = std::path::absolute(&path).unwrap_or(path);
            let image = decode(&path, true).map_err(|e| e.to_string())?;
            ThumbResult::Cover(CoverArt { path, image })
        }
        ThumbRequest::Recent(_) => return Ok(None),
    };
    Ok(Some(result))
}

/// Decodes an image file to premultiplied BGRA.
fn decode(path: &Path, cover: bool) -> windows::core::Result<Image> {
    // SAFETY: WIC objects are used on this thread only; the buffer is sized for the frame.
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let name: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        let decoder = factory.CreateDecoderFromFilename(
            PCWSTR(name.as_ptr()),
            None,
            GENERIC_READ,
            WICDecodeMetadataCacheOnDemand,
        )?;
        let frame = decoder.GetFrame(0)?;
        let clipper;
        let scaler;
        let source: &IWICBitmapSource = if cover {
            // Centre-crop square artwork and bound the upload, even for large folder images.
            let (mut w, mut h) = (0, 0);
            frame.GetSize(&mut w, &mut h)?;
            let d = w.min(h);
            if d == 0 || w > i32::MAX as u32 || h > i32::MAX as u32 {
                return Err(E_INVALIDARG.into());
            }
            clipper = factory.CreateBitmapClipper()?;
            let rect = WICRect {
                X: ((w - d) / 2) as i32,
                Y: ((h - d) / 2) as i32,
                Width: d as i32,
                Height: d as i32,
            };
            clipper.Initialize(&frame, &rect)?;
            if d > 1024 {
                scaler = factory.CreateBitmapScaler()?;
                scaler.Initialize(&clipper, 1024, 1024, WICBitmapInterpolationModeFant)?;
                &scaler
            } else {
                &clipper
            }
        } else {
            &frame
        };
        let converter = factory.CreateFormatConverter()?;
        converter.Initialize(
            source,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let (mut w, mut h) = (0u32, 0u32);
        converter.GetSize(&mut w, &mut h)?;
        let pitch = w.checked_mul(4).ok_or(E_INVALIDARG)?;
        let len = pitch
            .checked_mul(h)
            .filter(|&n| n > 0)
            .ok_or(E_INVALIDARG)?;
        let mut bgra = vec![0u8; len as usize];
        converter.CopyPixels(std::ptr::null(), pitch, &mut bgra)?;
        Ok(Image {
            width: w,
            height: h,
            bgra,
        })
    }
}
