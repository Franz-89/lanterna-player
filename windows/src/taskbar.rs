//! Taskbar thumbnail toolbar: previous, play/pause and next buttons. Their icons are glyphs of the
//! interface icon font rendered to white `HICON`s with a proper alpha channel.

use std::sync::atomic::{AtomicU32, Ordering};

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLIP_DEFAULT_PRECIS, CreateBitmap, CreateCompatibleDC, CreateDIBSection,
    CreateFontW, DEFAULT_CHARSET, DIB_RGB_COLORS, DT_CENTER, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW,
    FF_DONTCARE, FW_NORMAL, GetTextFaceW, HGDIOBJ, OUT_DEFAULT_PRECIS, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::{
    ITaskbarList3, TaskbarList, THB_FLAGS, THB_ICON, THB_TOOLTIP, THBF_DISABLED, THBF_ENABLED, THUMBBUTTON, THUMBBUTTONFLAGS,
};
use windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, DestroyIcon, HICON, ICONINFO, RegisterWindowMessageW, SM_CXSMICON};
use windows::core::{PCWSTR, w};

use crate::strings;
use crate::theme;
use crate::ui::widgets::glyph;
use crate::util::wide;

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

/// What the buttons show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ThumbState {
    pub playing: bool,
    pub has_media: bool,
    pub can_previous: bool,
    pub can_next: bool,
}

pub struct Taskbar {
    hwnd: HWND,
    list: ITaskbarList3,
    previous: HICON,
    next: HICON,
    play: HICON,
    pause: HICON,
    last: Option<ThumbState>,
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
        let list: ITaskbarList3 = unsafe { CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)? };
        // SAFETY: plain COM call.
        unsafe { list.HrInit()? };
        // SAFETY: plain query.
        let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, dpi) }.max(16);
        let icon = |g: char| render_icon(g, size).ok_or_else(windows::core::Error::from_thread);
        let t = Taskbar { hwnd, list, previous: icon(glyph::PREVIOUS)?, next: icon(glyph::NEXT)?, play: icon(glyph::PLAY)?, pause: icon(glyph::PAUSE)?, last: None };
        let button = |id: u32, icon: HICON, text: &str| THUMBBUTTON {
            dwMask: THB_ICON | THB_TOOLTIP | THB_FLAGS,
            iId: id,
            iBitmap: 0,
            hIcon: icon,
            szTip: tip(text),
            dwFlags: THBF_DISABLED,
        };
        let buttons = [
            button(BUTTON_PREVIOUS, t.previous, strings::ACC_PREVIOUS),
            button(BUTTON_PLAY_PAUSE, t.play, strings::ACC_PLAY),
            button(BUTTON_NEXT, t.next, strings::ACC_NEXT),
        ];
        // SAFETY: the array outlives the call.
        unsafe { t.list.ThumbBarAddButtons(hwnd, &buttons)? };
        Ok(t)
    }

    /// Brings the buttons in line with `state` (only when something changed).
    pub fn update(&mut self, state: ThumbState) {
        if self.last == Some(state) {
            return;
        }
        self.last = Some(state);
        let button = |id: u32, icon: HICON, text: &str, enabled: bool| THUMBBUTTON {
            dwMask: THB_ICON | THB_TOOLTIP | THB_FLAGS,
            iId: id,
            iBitmap: 0,
            hIcon: icon,
            szTip: tip(text),
            dwFlags: flags(enabled),
        };
        let buttons = [
            button(BUTTON_PREVIOUS, self.previous, strings::ACC_PREVIOUS, state.can_previous),
            button(
                BUTTON_PLAY_PAUSE,
                if state.playing { self.pause } else { self.play },
                if state.playing { strings::ACC_PAUSE } else { strings::ACC_PLAY },
                state.has_media,
            ),
            button(BUTTON_NEXT, self.next, strings::ACC_NEXT, state.can_next),
        ];
        // SAFETY: the array outlives the call.
        if let Err(e) = unsafe { self.list.ThumbBarUpdateButtons(self.hwnd, &buttons) } {
            log::debug!("cannot update the taskbar buttons: {e}");
        }
    }
}

impl Drop for Taskbar {
    fn drop(&mut self) {
        // SAFETY: the icons were created by `render_icon` and are destroyed once.
        unsafe {
            for icon in [self.previous, self.next, self.play, self.pause] {
                let _ = DestroyIcon(icon);
            }
        }
    }
}

/// Icon-font family installed on this system (first of the preferred list).
fn pick_face(hdc: windows::Win32::Graphics::Gdi::HDC, size: i32) -> windows::Win32::Graphics::Gdi::HFONT {
    let mut fallback = windows::Win32::Graphics::Gdi::HFONT::default();
    for name in theme::ICON_FONTS {
        let face = wide(name);
        // SAFETY: plain GDI calls; the face string outlives them.
        unsafe {
            let font = CreateFontW(
                -size * 3 / 4,
                0,
                0,
                0,
                FW_NORMAL.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                ANTIALIASED_QUALITY,
                FF_DONTCARE.0 as u32,
                PCWSTR(face.as_ptr()),
            );
            let old = SelectObject(hdc, HGDIOBJ(font.0));
            let mut got = [0u16; 64];
            let n = GetTextFaceW(hdc, Some(&mut got)).max(1) as usize - 1;
            SelectObject(hdc, old);
            if String::from_utf16_lossy(&got[..n]).eq_ignore_ascii_case(name) {
                return font;
            }
            if fallback.is_invalid() {
                fallback = font;
            } else {
                let _ = DeleteObject(HGDIOBJ(font.0));
            }
        }
    }
    fallback
}

/// White glyph on transparent, as straight-alpha BGRA pixels (`size` x `size`).
fn render_glyph(g: char, size: i32) -> Option<Vec<u32>> {
    let mut text = [0u16; 2];
    g.encode_utf16(&mut text);
    // SAFETY: GDI objects are created, used and released inside this block; the DIB memory is
    // owned by the bitmap, which outlives every read.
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
        let font = pick_face(hdc, size);
        let old_font = SelectObject(hdc, HGDIOBJ(font.0));
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, windows::Win32::Foundation::COLORREF(0x00FF_FFFF));
        let mut rect = RECT { left: 0, top: 0, right: size, bottom: size };
        DrawTextW(hdc, &mut text[..1], &mut rect, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        let pixels = std::slice::from_raw_parts(bits.cast::<u32>(), count)
            .iter()
            .map(|p| {
                let coverage = *p & 0xFF; // white on black: any channel is the coverage
                (coverage << 24) | 0x00FF_FFFF
            })
            .collect();
        SelectObject(hdc, old_font);
        SelectObject(hdc, old_bitmap);
        let _ = DeleteObject(HGDIOBJ(font.0));
        let _ = DeleteObject(HGDIOBJ(dib.0));
        let _ = DeleteDC(hdc);
        Some(pixels)
    }
}

fn render_icon(g: char, size: i32) -> Option<HICON> {
    let pixels = render_glyph(g, size)?;
    // SAFETY: the bitmaps are copied by CreateIconIndirect and released right after.
    unsafe {
        let color = CreateBitmap(size, size, 1, 32, Some(pixels.as_ptr().cast()));
        let mask = CreateBitmap(size, size, 1, 1, None);
        let info = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let icon = CreateIconIndirect(&info).ok();
        let _ = DeleteObject(HGDIOBJ(color.0));
        let _ = DeleteObject(HGDIOBJ(mask.0));
        icon
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyphs_render_as_light_shapes_with_alpha() {
        for g in [glyph::PLAY, glyph::PAUSE, glyph::PREVIOUS, glyph::NEXT] {
            let px = render_glyph(g, 24).expect("rendering");
            let covered = px.iter().filter(|p| **p >> 24 > 128).count();
            assert!(covered > 20 && covered < 24 * 24 / 2, "glyph {g:?} covers {covered} pixels");
            assert!(px.iter().all(|p| p & 0x00FF_FFFF == 0x00FF_FFFF), "colour is white");
        }
    }

    #[test]
    fn tooltips_are_truncated_and_terminated() {
        let t = tip(&"x".repeat(400));
        assert_eq!(t[258], u16::from(b'x'));
        assert_eq!(t[259], 0);
        assert_eq!(tip("ab")[..3], [97, 98, 0]);
    }
}
