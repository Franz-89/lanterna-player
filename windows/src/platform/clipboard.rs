//! Clipboard text used by the address shortcut and playback reports.

use windows::Win32::Foundation::{GlobalFree, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::core::{Error, Result};

struct Clipboard;

impl Clipboard {
    fn open(owner: HWND) -> Result<Self> {
        // SAFETY: the live owner belongs to the calling UI thread.
        unsafe { OpenClipboard(Some(owner))? };
        Ok(Self)
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        // SAFETY: only constructed after successfully opening the clipboard on this thread.
        let _ = unsafe { CloseClipboard() };
    }
}

pub fn read(owner: HWND) -> Result<String> {
    let _clipboard = Clipboard::open(owner)?;
    // SAFETY: CF_UNICODETEXT is a global allocation owned by the clipboard. The slice is bounded
    // by the allocation and used only while locked. The clipboard remains open until we finish.
    unsafe {
        let handle = HGLOBAL(GetClipboardData(u32::from(CF_UNICODETEXT.0))?.0);
        let count = GlobalSize(handle) / size_of::<u16>();
        let ptr = GlobalLock(handle).cast::<u16>();
        if ptr.is_null() {
            return Err(Error::from_thread());
        }
        let text = std::slice::from_raw_parts(ptr, count);
        let end = text.iter().position(|&c| c == 0).unwrap_or(count);
        let result = String::from_utf16_lossy(&text[..end]);
        let _ = GlobalUnlock(handle);
        Ok(result)
    }
}

pub fn write(owner: HWND, text: &str) -> Result<()> {
    let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let _clipboard = Clipboard::open(owner)?;
    // SAFETY: the allocation has room for the full NUL-terminated text. Ownership transfers
    // only after SetClipboardData succeeds, and is reclaimed here on failure.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, text.len() * size_of::<u16>())?;
        let copy = || {
            let ptr = GlobalLock(memory).cast::<u16>();
            if ptr.is_null() {
                return Err(Error::from_thread());
            }
            std::ptr::copy_nonoverlapping(text.as_ptr(), ptr, text.len());
            let _ = GlobalUnlock(memory);
            EmptyClipboard()?;
            SetClipboardData(
                u32::from(CF_UNICODETEXT.0),
                Some(windows::Win32::Foundation::HANDLE(memory.0)),
            )?;
            Ok(())
        };
        let result = copy();
        if result.is_err() {
            let _ = GlobalFree(Some(memory));
        }
        result
    }
}
