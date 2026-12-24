//! Taskbar thumbnail toolbar: previous, play/pause and next buttons. Their icons are vector
//! paths rendered via Direct2D to white `HICON`s with a proper alpha channel. It also drives the
//! progress shown on the taskbar button.

use std::time::{Duration, Instant};

use std::sync::atomic::{AtomicU32, Ordering};

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_RENDER_TARGET_PROPERTIES, D2D1CreateFactory,
    ID2D1Factory,
};
use windows::Win32::Graphics::Dwm::{
    DWMWA_DISALLOW_PEEK, DWMWA_FORCE_ICONIC_REPRESENTATION, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, HGDIOBJ, SelectObject,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows::Win32::UI::Shell::{
    ITaskbarList3, TBPF_NOPROGRESS, TBPF_NORMAL, TBPF_PAUSED, THB_FLAGS, THB_ICON, THB_TOOLTIP,
    THBF_DISABLED, THBF_ENABLED, THUMBBUTTON, THUMBBUTTONFLAGS, TaskbarList,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, DestroyIcon, HICON, ICONINFO, RegisterWindowMessageW, SM_CXSMICON,
};
use windows::core::w;
use windows_numerics::Matrix3x2;

use crate::draw::icons::{Icon, build_geometry};
use crate::strings;

pub const BUTTON_PREVIOUS: u32 = 1;
pub const BUTTON_PLAY_PAUSE: u32 = 2;
pub const BUTTON_NEXT: u32 = 3;

/// The registered `TaskbarButtonCreated` message; 0 until [`register_messages`] ran.
static BUTTON_CREATED: AtomicU32 = AtomicU32::new(0);

/// Registers the message the shell sends once the window's taskbar button exists.
pub fn register_messages() {
    // SAFETY: registering a window message by name.
    let id = unsafe { RegisterWindowMessageW(w!("TaskbarButtonCreated")) };
    BUTTON_CREATED.store(id, Ordering::Relaxed);
}

pub fn is_button_created(msg: u32) -> bool {
    msg != 0 && msg == BUTTON_CREATED.load(Ordering::Relaxed)
}

/// Lets Explorer show an icon instead of the video window for unpreviewable streams.
pub(crate) fn set_iconic_preview(hwnd: HWND, iconic: bool) {
    let value = i32::from(iconic);
    for attr in [DWMWA_FORCE_ICONIC_REPRESENTATION, DWMWA_DISALLOW_PEEK] {
        // SAFETY: both attributes take a pointer to a BOOL on this live window.
        let result = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                attr,
                (&raw const value).cast(),
                size_of::<i32>() as u32,
            )
        };
        if let Err(e) = result {
            log::debug!("cannot set taskbar preview mode: {e}");
        }
    }
}

/// What the buttons show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ThumbState {
    pub playing: bool,
    pub has_media: bool,
    pub can_previous: bool,
    pub can_next: bool,
}

/// What the taskbar button's progress bar shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    /// No bar: nothing loaded, unknown duration (live streams), ended or failed.
    None,
    /// Green bar while playing; per-mille (0..=1000) of the duration.
    Normal(u32),
    /// Yellow bar while paused.
    Paused(u32),
}

/// Maps the playback state to the progress to show.
pub fn progress_for(
    has_media: bool,
    paused: bool,
    ended: bool,
    position: f64,
    duration: f64,
) -> Progress {
    if !has_media || ended || !duration.is_finite() || duration <= 0.0 || !position.is_finite() {
        return Progress::None;
    }
    let permille = (position / duration * 1000.0).round().clamp(0.0, 1000.0) as u32;
    if paused {
        Progress::Paused(permille)
    } else {
        Progress::Normal(permille)
    }
}

/// Minimum time between two value-only progress updates.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(500);

/// Decides which progress changes are worth sending to the shell.
#[derive(Debug, Default)]
pub struct ProgressGate {
    sent: Option<(Progress, Instant)>,
}

impl ProgressGate {
    /// `Some(p)` when `p` must be sent now: any change of state at once, a changed per-mille value
    /// at most every [`PROGRESS_INTERVAL`].
    pub fn next(&mut self, p: Progress, now: Instant) -> Option<Progress> {
        let due = match self.sent {
            None => true,
            Some((last, _)) if last == p => false,
            Some((last, at)) => {
                std::mem::discriminant(&last) != std::mem::discriminant(&p)
                    || now.duration_since(at) >= PROGRESS_INTERVAL
            }
        };
        due.then(|| {
            self.sent = Some((p, now));
            p
        })
    }

    /// Forgets what was sent (the taskbar button was recreated).
    pub fn reset(&mut self) {
        self.sent = None;
    }
}

pub struct Taskbar {
    hwnd: HWND,
    list: ITaskbarList3,
    /// The pictures of [`ICONS`].
    icons: [HICON; 4],
    last: Option<(ThumbState, strings::Lang)>,
    gate: ProgressGate,
}

/// Previous, next, play and pause: the order of `Taskbar::icons`.
const ICONS: [Icon; 4] = [
    Icon::SkipPrevious,
    Icon::SkipNext,
    Icon::PlayArrow,
    Icon::Pause,
];

/// Destroys icons made by `render_icon`; a null one is harmless.
fn destroy(icons: &[HICON]) {
    for icon in icons {
        // SAFETY: each icon was created by `render_icon` and is given up by its only owner.
        unsafe {
            let _ = DestroyIcon(*icon);
        }
    }
}

fn tip(text: &str) -> [u16; 260] {
    let mut out = [0u16; 260];
    for (slot, unit) in out.iter_mut().take(259).zip(text.encode_utf16()) {
        *slot = unit;
    }
    out
}

fn flags(enabled: bool) -> THUMBBUTTONFLAGS {
    if enabled { THBF_ENABLED } else { THBF_DISABLED }
}

impl Taskbar {
    /// Adds the three buttons. Call after the shell announced the taskbar button.
    pub fn new(hwnd: HWND, dpi: u32) -> windows::core::Result<Taskbar> {
        // SAFETY: COM is initialised on the UI thread; the interface is used on this thread only.
        let list: ITaskbarList3 =
            unsafe { CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)? };
        // SAFETY: plain COM call.
        unsafe { list.HrInit()? };
        // The struct exists before the icons do, so `Drop` destroys the ones already made when a later
        // one (or `ThumbBarAddButtons`) fails; destroying a null icon is harmless.
        let mut t = Taskbar {
            hwnd,
            list,
            icons: [HICON::default(); 4],
            last: None,
            gate: ProgressGate::default(),
        };
        t.draw_icons(dpi)?;
        // The buttons start disabled, until the first `update` brings them in line with the player.
        let buttons = t.buttons(ThumbState::default());
        // SAFETY: the array outlives the call.
        unsafe { t.list.ThumbBarAddButtons(hwnd, &buttons)? };
        Ok(t)
    }

    /// Draws the icons in the size of small icons at `dpi`, in place of the ones held. When one fails the old ones stay.
    fn draw_icons(&mut self, dpi: u32) -> windows::core::Result<()> {
        // SAFETY: plain query.
        let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, dpi) }.max(16);
        let mut drawn = [HICON::default(); 4];
        for (slot, icon) in drawn.iter_mut().zip(ICONS) {
            match render_icon(icon, size) {
                Some(icon) => *slot = icon,
                None => {
                    let error = windows::core::Error::from_thread();
                    destroy(&drawn);
                    return Err(error);
                }
            }
        }
        destroy(&std::mem::replace(&mut self.icons, drawn));
        Ok(())
    }

    /// The window moved to a monitor with another scale: the buttons get icons of its size.
    pub fn set_dpi(&mut self, dpi: u32) {
        let shown = self.last.map(|(state, _)| state).unwrap_or_default();
        match self.draw_icons(dpi) {
            Ok(()) => {
                // The shell keeps the old handles until it is told of the new ones.
                self.last = None;
                self.update(shown);
            }
            Err(e) => log::debug!("cannot draw the taskbar icons again: {e}"),
        }
    }

    /// The three button descriptors (previous, play/pause, next) for `state`.
    fn buttons(&self, state: ThumbState) -> [THUMBBUTTON; 3] {
        let [previous, next, play, pause] = self.icons;
        let button = |id: u32, icon: HICON, text: &str, enabled: bool| THUMBBUTTON {
            dwMask: THB_ICON | THB_TOOLTIP | THB_FLAGS,
            iId: id,
            iBitmap: 0,
            hIcon: icon,
            szTip: tip(text),
            dwFlags: flags(enabled),
        };
        [
            button(
                BUTTON_PREVIOUS,
                previous,
                strings::acc_previous(),
                state.can_previous,
            ),
            button(
                BUTTON_PLAY_PAUSE,
                if state.playing { pause } else { play },
                if state.playing {
                    strings::acc_pause()
                } else {
                    strings::acc_play()
                },
                state.has_media,
            ),
            button(BUTTON_NEXT, next, strings::acc_next(), state.can_next),
        ]
    }

    /// Shows `progress` on the taskbar button, throttled (see [`ProgressGate`]).
    pub fn set_progress(&mut self, progress: Progress) {
        let Some(p) = self.gate.next(progress, Instant::now()) else {
            return;
        };
        log::debug!("taskbar progress: {p:?}");
        // SAFETY: plain COM calls on the UI thread.
        let result = unsafe {
            match p {
                Progress::None => self.list.SetProgressState(self.hwnd, TBPF_NOPROGRESS),
                Progress::Normal(v) | Progress::Paused(v) => {
                    let flag = if matches!(p, Progress::Paused(_)) {
                        TBPF_PAUSED
                    } else {
                        TBPF_NORMAL
                    };
                    self.list
                        .SetProgressState(self.hwnd, flag)
                        .and_then(|()| self.list.SetProgressValue(self.hwnd, u64::from(v), 1000))
                }
            }
        };
        if let Err(e) = result {
            log::debug!("cannot update the taskbar progress: {e}");
            self.gate.reset();
        }
    }

    /// Brings the buttons in line with `state` (only when something changed).
    pub fn update(&mut self, state: ThumbState) {
        let current = (state, strings::language());
        if self.last == Some(current) {
            return;
        }
        let buttons = self.buttons(state);
        // SAFETY: the array outlives the call.
        if let Err(e) = unsafe { self.list.ThumbBarUpdateButtons(self.hwnd, &buttons) } {
            log::debug!("cannot update the taskbar buttons: {e}");
        } else {
            self.last = Some(current);
        }
    }
}

impl Drop for Taskbar {
    fn drop(&mut self) {
        destroy(&self.icons);
    }
}

/// White vector icon on transparent, as straight-alpha BGRA pixels (`size` x `size`).
fn render_icon_pixels(icon: Icon, size: i32) -> Option<Vec<u32>> {
    // SAFETY: GDI and Direct2D objects are created, used and released inside this block; the DIB
    // memory is owned by the bitmap, which outlives every read.
    unsafe {
        let hdc = CreateCompatibleDC(None);
        if hdc.is_invalid() {
            return None;
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let Ok(dib) = CreateDIBSection(Some(hdc), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(hdc);
            return None;
        };
        let count = (size * size) as usize;
        std::ptr::write_bytes(bits.cast::<u32>(), 0, count);
        let old_bitmap = SelectObject(hdc, HGDIOBJ(dib.0));

        let pixels = (|| -> Option<Vec<u32>> {
            let factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).ok()?;
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                ..Default::default()
            };
            let rt = factory.CreateDCRenderTarget(&props).ok()?;
            let rect = RECT {
                left: 0,
                top: 0,
                right: size,
                bottom: size,
            };
            rt.BindDC(hdc, &rect).ok()?;
            let geom = build_geometry(&factory, icon).ok()?;
            let brush = rt
                .CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 1.0,
                    },
                    None,
                )
                .ok()?;
            let k = size as f32 / 24.0;
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));
            rt.SetTransform(&Matrix3x2 {
                m11: k,
                m12: 0.0,
                m21: 0.0,
                m22: k,
                m31: 0.0,
                m32: 0.0,
            });
            rt.FillGeometry(&geom, &brush, None);
            rt.EndDraw(None, None).ok()?;
            let _ = GdiFlush();
            Some(std::slice::from_raw_parts(bits.cast::<u32>(), count).to_vec())
        })();

        SelectObject(hdc, old_bitmap);
        let _ = DeleteObject(HGDIOBJ(dib.0));
        let _ = DeleteDC(hdc);
        pixels
    }
}

/// Builds a top-down 1-bpp WORD-aligned AND mask (`1` = transparent where `alpha == 0`, `0` =
/// opaque where `alpha > 0`) matching `CreateBitmap` / `ICONINFO` rules.
fn alpha_mask_bits(pixels: &[u32], size: usize) -> Vec<u8> {
    let stride = size.div_ceil(16) * 2;
    let mut mask = vec![0u8; stride * size];
    for y in 0..size {
        for x in 0..size {
            if (pixels[y * size + x] >> 24) == 0 {
                mask[y * stride + (x >> 3)] |= 0x80 >> (x & 7);
            }
        }
    }
    mask
}

fn render_icon(icon: Icon, size: i32) -> Option<HICON> {
    let pixels = render_icon_pixels(icon, size)?;
    let mask_bits = alpha_mask_bits(&pixels, size as usize);
    let info_hdr = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            biHeight: -size,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: bitmaps are owned for the CreateIconIndirect call and released immediately after.
    unsafe {
        let mut color_bits = std::ptr::null_mut();
        let Ok(color) = CreateDIBSection(None, &info_hdr, DIB_RGB_COLORS, &mut color_bits, None, 0)
        else {
            return None;
        };
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), color_bits.cast::<u32>(), pixels.len());
        let _ = GdiFlush();
        let mask = CreateBitmap(size, size, 1, 1, Some(mask_bits.as_ptr().cast()));
        let icon = if !mask.is_invalid() {
            let info = ICONINFO {
                fIcon: true.into(),
                xHotspot: 0,
                yHotspot: 0,
                hbmMask: mask,
                hbmColor: color,
            };
            CreateIconIndirect(&info).ok()
        } else {
            None
        };
        let _ = DeleteObject(HGDIOBJ(color.0));
        if !mask.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(mask.0));
        }
        icon
    }
}

#[cfg(test)]
mod tests;
