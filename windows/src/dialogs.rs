//! System dialogs and folders: the open-file dialog (run on its own thread so the message loop
//! never re-enters application code) and the Pictures folder for screenshots.

use std::path::PathBuf;
use std::sync::Mutex;

use lanterna_core::formats::{AUDIO_EXTENSIONS, VIDEO_EXTENSIONS};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOLDERID_Pictures, FileOpenDialog, FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST, IFileOpenDialog, KF_FLAG_DEFAULT,
    SHGetKnownFolderPath, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    IDOK, IDYES, MB_ICONINFORMATION, MB_OKCANCEL, MB_SETFOREGROUND, MB_YESNO, MessageBoxW, PostMessageW,
};
use windows::core::PCWSTR;

use crate::strings;
use crate::util::wide;

/// What the open dialog is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickKind {
    Media,
    Subtitles,
}

/// Buttons of [`ask`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Buttons {
    OkCancel,
    YesNo,
    /// A download and its cancellation.
    Download,
    /// Translate the subtitles, or decline the offer.
    #[allow(dead_code, reason = "used by the automatic translation flow")]
    Translate,
    /// Delete the downloaded translation model (default), or keep it on disk.
    DeleteKeep,
}

/// Shows a message with two buttons and returns true for OK or Yes. Blocks: call it from a worker thread.
pub fn ask(owner: HWND, text: &str, buttons: Buttons) -> bool {
    match crate::confirm::show(owner, text, buttons) {
        Ok(answer) => answer,
        Err(e) => {
            log::warn!("cannot show the dialog, using the system one: {e}");
            system_ask(owner, text, buttons)
        }
    }
}

/// Like [`ask`], with an initially unticked check box. Returns the answer and the state of the box.
#[allow(dead_code, reason = "called by the automatic translation flow")]
pub fn ask_with_check(owner: HWND, text: &str, buttons: Buttons, check: &str) -> (bool, bool) {
    match crate::confirm::show_with_check(owner, text, buttons, check) {
        Ok(answer) => answer,
        Err(e) => {
            log::warn!("cannot show the dialog, using the system one: {e}");
            (system_ask(owner, text, buttons), false)
        }
    }
}

/// Like [`ask`], for a question that belongs to a run in a worker thread: when `stop` is set (the run was
/// cancelled) the dialog is not opened, or is closed if it is open, and the answer is no.
pub fn ask_unless_stopped(owner: HWND, text: &str, buttons: Buttons, stop: &std::sync::Arc<std::sync::atomic::AtomicBool>) -> bool {
    if stop.load(std::sync::atomic::Ordering::SeqCst) {
        return false;
    }
    match crate::confirm::show_unless(owner, text, buttons, Some(std::sync::Arc::clone(stop))) {
        Ok(answer) => answer && !stop.load(std::sync::atomic::Ordering::SeqCst),
        Err(e) => {
            log::warn!("cannot show the dialog, using the system one: {e}");
            !stop.load(std::sync::atomic::Ordering::SeqCst) && system_ask(owner, text, buttons)
        }
    }
}

/// The system message box, for when the dialog of the application cannot be created.
fn system_ask(owner: HWND, text: &str, buttons: Buttons) -> bool {
    let (text, title) = (wide(text), wide(strings::app_name()));
    let style = MB_ICONINFORMATION | MB_SETFOREGROUND
        | if matches!(buttons, Buttons::YesNo | Buttons::Translate | Buttons::DeleteKeep) { MB_YESNO } else { MB_OKCANCEL };
    // SAFETY: NUL-terminated strings outliving the call; the owner is only used to place the box.
    let answer = unsafe { MessageBoxW(Some(owner), PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), style) };
    answer == IDOK || answer == IDYES
}

/// Subtitle formats mpv reads.
const SUBTITLE_EXTENSIONS: &[&str] = &["srt", "ass", "ssa", "sub", "vtt", "sup", "smi", "idx"];

/// Path picked in the dialog, waiting for the UI thread to collect it.
static PICKED: Mutex<Option<(PickKind, PathBuf)>> = Mutex::new(None);

pub fn take_picked() -> Option<(PickKind, PathBuf)> {
    PICKED.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Opens the file dialog on a worker thread; posts `message` to `hwnd` when a file was chosen.
pub fn pick_file(hwnd: HWND, message: u32, kind: PickKind) {
    let raw = hwnd.0 as isize;
    let spawned = std::thread::Builder::new().name("lanterna-open-dialog".into()).spawn(move || {
        let owner = HWND(raw as *mut _);
        match show(owner, kind) {
            Ok(Some(path)) => {
                *PICKED.lock().unwrap_or_else(|e| e.into_inner()) = Some((kind, path));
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

fn show(owner: HWND, kind: PickKind) -> windows::core::Result<Option<PathBuf>> {
    // SAFETY: COM is initialised for this thread and released before returning; all strings
    // handed to the dialog outlive the calls that use them.
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let result = (|| {
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            let pattern = |extensions: &[&str]| extensions.iter().map(|e| format!("*.{e}")).collect::<Vec<_>>().join(";");
            let mut types = if kind == PickKind::Media {
                let video = pattern(VIDEO_EXTENSIONS);
                let audio = pattern(AUDIO_EXTENSIONS);
                vec![(strings::media_files(), format!("{video};{audio}")), (strings::video_files(), video), (strings::audio_files(), audio)]
            } else {
                vec![(strings::subtitle_files(), pattern(SUBTITLE_EXTENSIONS))]
            };
            types.push((strings::all_files(), "*.*".into()));
            let types: Vec<_> = types.into_iter().map(|(name, spec)| (wide(name), wide(&spec))).collect();
            let filters: Vec<_> = types.iter().map(|(name, spec)| COMDLG_FILTERSPEC {
                pszName: PCWSTR(name.as_ptr()), pszSpec: PCWSTR(spec.as_ptr()),
            }).collect();
            dialog.SetFileTypes(&filters)?;
            dialog.SetFileTypeIndex(1)?;
            let title = wide(if kind == PickKind::Media { strings::open_dialog_title() } else { strings::load_subtitles_title() });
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
        s.map(|s| PathBuf::from(s).join(strings::app_name()))
    }
}
