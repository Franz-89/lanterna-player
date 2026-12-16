//! System dialogs and folders: the open-file dialog (run on its own thread so the message loop
//! never re-enters application code) and the Pictures folder for screenshots.

use std::path::PathBuf;
use std::sync::Mutex;

use lanterna_core::playlist::VIDEO_EXTENSIONS;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOLDERID_Pictures, FileOpenDialog, FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST, IFileOpenDialog, KF_FLAG_DEFAULT,
    SHGetKnownFolderPath, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::PCWSTR;

use crate::strings;
use crate::util::wide;

/// Path picked in the dialog, waiting for the UI thread to collect it.
static PICKED: Mutex<Option<PathBuf>> = Mutex::new(None);

pub fn take_picked() -> Option<PathBuf> {
    PICKED.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Opens the file dialog on a worker thread; posts `message` to `hwnd` when a file was chosen.
pub fn open_file_dialog(hwnd: HWND, message: u32) {
    let raw = hwnd.0 as isize;
    let spawned = std::thread::Builder::new().name("lanterna-open-dialog".into()).spawn(move || {
        let owner = HWND(raw as *mut _);
        match show(owner) {
            Ok(Some(path)) => {
                *PICKED.lock().unwrap_or_else(|e| e.into_inner()) = Some(path);
                // SAFETY: posting to a window handle; a destroyed window only makes the call fail.
                unsafe {
                    let _ = PostMessageW(Some(owner), message, WPARAM(0), LPARAM(0));
                }
            }
            Ok(None) => {}
            Err(e) => log::warn!("open dialog failed: {e}"),
        }
    });
    if let Err(e) = spawned {
        log::warn!("cannot start the open dialog thread: {e}");
    }
}

fn show(owner: HWND) -> windows::core::Result<Option<PathBuf>> {
    // SAFETY: COM is initialised for this thread and released before returning; all strings
    // handed to the dialog outlive the calls that use them.
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let result = (|| {
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            let patterns: Vec<String> = VIDEO_EXTENSIONS.iter().map(|e| format!("*.{e}")).collect();
            let video_name = wide(strings::VIDEO_FILES);
            let video_spec = wide(&patterns.join(";"));
            let all_name = wide(strings::ALL_FILES);
            let all_spec = wide("*.*");
            let filters = [
                COMDLG_FILTERSPEC { pszName: PCWSTR(video_name.as_ptr()), pszSpec: PCWSTR(video_spec.as_ptr()) },
                COMDLG_FILTERSPEC { pszName: PCWSTR(all_name.as_ptr()), pszSpec: PCWSTR(all_spec.as_ptr()) },
            ];
            dialog.SetFileTypes(&filters)?;
            dialog.SetFileTypeIndex(1)?;
            let title = wide(strings::OPEN_DIALOG_TITLE);
            dialog.SetTitle(PCWSTR(title.as_ptr()))?;
            let options = dialog.GetOptions()?;
            dialog.SetOptions(options | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST)?;
            if dialog.Show(Some(owner)).is_err() {
                return Ok(None); // cancelled
            }
            let item = dialog.GetResult()?;
            let name = item.GetDisplayName(SIGDN_FILESYSPATH)?;
            let path = name.to_string().ok().map(PathBuf::from);
            CoTaskMemFree(Some(name.0 as *const _));
            Ok(path)
        })();
        if com {
            CoUninitialize();
        }
        result
    }
}

/// `Pictures\Lanterna`, where screenshots go.
pub fn screenshots_dir() -> Option<PathBuf> {
    // SAFETY: the returned string is copied and freed with CoTaskMemFree.
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Pictures, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(|s| PathBuf::from(s).join(strings::APP_NAME))
    }
}
