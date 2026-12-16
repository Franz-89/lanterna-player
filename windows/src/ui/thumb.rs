//! Seek-preview thumbnails: a worker thread owns the core `ThumbnailGenerator` (a second, headless
//! mpv), decodes the JPEG it produces with WIC and hands premultiplied BGRA pixels to the UI.
//!
//! Only the newest request matters: a request replaces the pending one, and results of requests
//! made obsolete by [`ThumbWorker::cancel`] are dropped instead of being posted.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use lanterna_core::ThumbnailGenerator;
use lanterna_core::mpv::MpvLib;
use windows::Win32::Foundation::{GENERIC_READ, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory, WICBitmapDitherTypeNone,
    WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::PCWSTR;

use crate::util::wide;

#[derive(Debug, Clone)]
pub struct ThumbRequest {
    pub path: PathBuf,
    pub secs: f64,
}

/// A decoded preview.
pub struct ThumbImage {
    pub secs: f64,
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

struct Slot {
    request: Option<(u64, ThumbRequest)>,
    result: Option<ThumbImage>,
    stop: bool,
}

struct Shared {
    slot: Mutex<Slot>,
    cv: Condvar,
    generation: AtomicU64,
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
            slot: Mutex::new(Slot { request: None, result: None, stop: false }),
            cv: Condvar::new(),
            generation: AtomicU64::new(0),
            failed: AtomicBool::new(false),
        });
        let worker = Arc::clone(&shared);
        let hwnd_raw = hwnd.0 as isize;
        let spawned = std::thread::Builder::new().name("lanterna-thumbs".into()).spawn(move || {
            run(&worker, &libmpv, &cache_dir, hwnd_raw, message);
        });
        if let Err(e) = spawned {
            log::warn!("cannot start the thumbnail thread: {e}");
            shared.failed.store(true, Ordering::SeqCst);
        }
        ThumbWorker { shared }
    }

    /// True once the generator could not be created or a thumbnail kept failing.
    pub fn unavailable(&self) -> bool {
        self.shared.failed.load(Ordering::SeqCst)
    }

    pub fn request(&self, req: ThumbRequest) {
        let gen_id = self.shared.generation.load(Ordering::SeqCst);
        lock(&self.shared.slot).request = Some((gen_id, req));
        self.shared.cv.notify_one();
    }

    /// Forgets pending work and the result of any request in flight.
    pub fn cancel(&self) {
        self.shared.generation.fetch_add(1, Ordering::SeqCst);
        let mut s = lock(&self.shared.slot);
        s.request = None;
        s.result = None;
    }

    pub fn take_result(&self) -> Option<ThumbImage> {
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
    // SAFETY: COM is initialised and uninitialised on this thread only.
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let mut generator: Option<ThumbnailGenerator> = None;
    loop {
        let (gen_id, req) = {
            let mut s = lock(&shared.slot);
            loop {
                if s.stop {
                    drop(s);
                    if com {
                        // SAFETY: paired with the successful CoInitializeEx above.
                        unsafe { CoUninitialize() };
                    }
                    return;
                }
                if let Some(r) = s.request.take() {
                    break r;
                }
                s = shared.cv.wait(s).unwrap_or_else(|e| e.into_inner());
            }
        };
        if generator.is_none() {
            generator = MpvLib::load(libmpv).and_then(|lib| ThumbnailGenerator::new(lib, cache_dir)).map_err(|e| log::warn!("thumbnails unavailable: {e}")).ok();
            if generator.is_none() {
                shared.failed.store(true, Ordering::SeqCst);
                continue;
            }
        }
        let Some(g) = generator.as_ref() else { continue };
        let produced = g.thumbnail_at(&req.path, req.secs).map_err(|e| e.to_string()).and_then(|p| decode(&p).map_err(|e| e.to_string()));
        match produced {
            Ok((width, height, bgra)) => {
                if gen_id == shared.generation.load(Ordering::SeqCst) {
                    lock(&shared.slot).result = Some(ThumbImage { secs: req.secs, width, height, bgra });
                    // SAFETY: posting to a window handle; a stale handle only makes the call fail.
                    unsafe {
                        let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), message, WPARAM(0), LPARAM(0));
                    }
                }
            }
            Err(e) => log::debug!("thumbnail at {:.1}s failed: {e}", req.secs),
        }
    }
}

/// Decodes an image file to premultiplied BGRA.
fn decode(path: &Path) -> windows::core::Result<(u32, u32, Vec<u8>)> {
    // SAFETY: WIC objects are used on this thread only; the buffer is sized for the frame.
    unsafe {
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let name = wide(&path.to_string_lossy());
        let decoder = factory.CreateDecoderFromFilename(PCWSTR(name.as_ptr()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
        let frame = decoder.GetFrame(0)?;
        let converter = factory.CreateFormatConverter()?;
        converter.Initialize(&frame, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let (mut w, mut h) = (0u32, 0u32);
        converter.GetSize(&mut w, &mut h)?;
        let mut buf = vec![0u8; w as usize * h as usize * 4];
        converter.CopyPixels(std::ptr::null(), w * 4, &mut buf)?;
        Ok((w, h, buf))
    }
}
