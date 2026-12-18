//! System dialogs and folders: the open-file dialog (run on its own thread so the message loop
//! never re-enters application code) and the Pictures folder for screenshots.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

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
use windows::Win32::UI::Controls::{
    TASKDIALOG_BUTTON, TASKDIALOGCONFIG, TASKDIALOGCONFIG_0, TD_INFORMATION_ICON, TDF_ALLOW_DIALOG_CANCELLATION,
    TDF_CALLBACK_TIMER, TDF_POSITION_RELATIVE_TO_WINDOW, TDM_CLICK_BUTTON, TDN_TIMER, TaskDialogIndirect,
};
use windows::Win32::UI::WindowsAndMessaging::{
    IDOK, IDYES, MB_ICONINFORMATION, MB_OKCANCEL, MB_SETFOREGROUND, MB_YESNO, MessageBoxW, PostMessageW, SendMessageW,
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
            system_ask(owner, text, buttons, None)
        }
    }
}

/// Like [`ask`], with an initially unticked check box. Returns the answer and the state of the box.
/// Given `stop`, the question can be withdrawn like that of [`ask_unless_stopped`]: it is not opened when
/// the flag is already set, it closes when the flag is set, and then the answer is no with the box unticked.
pub fn ask_with_check(owner: HWND, text: &str, buttons: Buttons, check: &str, stop: Option<&Arc<AtomicBool>>) -> (bool, bool) {
    let stopped = || stop.is_some_and(|stop| stop.load(Ordering::SeqCst));
    if stopped() {
        return (false, false);
    }
    match crate::confirm::show_with_check(owner, text, buttons, check, stop.map(Arc::clone)) {
        Ok(_) if stopped() => (false, false),
        Ok(answer) => answer,
        Err(e) => {
            log::warn!("cannot show the dialog, using the system one: {e}");
            if stopped() {
                return (false, false);
            }
            let answer = system_ask(owner, text, buttons, stop);
            (answer && !stopped(), false)
        }
    }
}

/// Like [`ask`], for a question that belongs to a run in a worker thread: when `stop` is set (the run was
/// cancelled) the dialog is not opened, or is closed if it is open, and the answer is no.
pub fn ask_unless_stopped(owner: HWND, text: &str, buttons: Buttons, stop: &Arc<AtomicBool>) -> bool {
    if stop.load(Ordering::SeqCst) {
        return false;
    }
    match crate::confirm::show_unless(owner, text, buttons, Some(Arc::clone(stop))) {
        Ok(answer) => answer && !stop.load(Ordering::SeqCst),
        Err(e) => {
            log::warn!("cannot show the dialog, using the system one: {e}");
            !stop.load(Ordering::SeqCst) && system_ask(owner, text, buttons, Some(stop)) && !stop.load(Ordering::SeqCst)
        }
    }
}

/// Ids of the two buttons of the fallback dialog; the first is the default.
const PRIMARY: i32 = 101;
const SECONDARY: i32 = 102;

/// The fallback dialog asks the callback whether to close itself, on every tick of its timer.
fn withdrawn_on_tick(msg: u32, stop: &AtomicBool) -> bool {
    msg == TDN_TIMER.0 as u32 && stop.load(Ordering::SeqCst)
}

/// Callback of the fallback dialog. `data` is the address of the `AtomicBool` of the run it belongs to.
unsafe extern "system" fn fallback_callback(
    hwnd: HWND,
    msg: u32,
    _wparam: WPARAM,
    _lparam: LPARAM,
    data: isize,
) -> windows::core::HRESULT {
    // SAFETY: `data` points into an `Arc<AtomicBool>` that `system_ask` keeps alive until the dialog has returned.
    let stop = unsafe { &*(data as *const AtomicBool) };
    if withdrawn_on_tick(msg, stop) {
        // SAFETY: a message to the dialog this callback was called for; "clicking" the second button closes it as a no.
        unsafe { SendMessageW(hwnd, TDM_CLICK_BUTTON.0 as u32, Some(WPARAM(SECONDARY as usize)), Some(LPARAM(0))) };
    }
    windows::core::HRESULT(0)
}

/// The system dialog, for when the dialog of the application cannot be created. Its buttons carry the same
/// words as that dialog (so a deletion says "Delete" and "Keep", the first being the default) and, given
/// `stop`, it closes as a no within a fraction of a second after that flag is set.
fn system_ask(owner: HWND, text: &str, buttons: Buttons, stop: Option<&Arc<AtomicBool>>) -> bool {
    let [primary, secondary] = crate::confirm::label_keys(buttons).map(|key| wide(strings::text(key)));
    let (content, title) = (wide(text), wide(strings::app_name()));
    let list = [
        TASKDIALOG_BUTTON { nButtonID: PRIMARY, pszButtonText: PCWSTR(primary.as_ptr()) },
        TASKDIALOG_BUTTON { nButtonID: SECONDARY, pszButtonText: PCWSTR(secondary.as_ptr()) },
    ];
    // Without a flag to watch, the callback has one that is never set.
    let never = Arc::new(AtomicBool::new(false));
    let watched = stop.unwrap_or(&never);
    let config = TASKDIALOGCONFIG {
        cbSize: std::mem::size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: owner,
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW | TDF_CALLBACK_TIMER,
        pszWindowTitle: PCWSTR(title.as_ptr()),
        Anonymous1: TASKDIALOGCONFIG_0 { pszMainIcon: TD_INFORMATION_ICON },
        pszContent: PCWSTR(content.as_ptr()),
        cButtons: list.len() as u32,
        pButtons: list.as_ptr(),
        nDefaultButton: PRIMARY,
        pfCallback: Some(fallback_callback),
        lpCallbackData: Arc::as_ptr(watched) as isize,
        ..Default::default()
    };
    let mut chosen = 0i32;
    // SAFETY: the configuration and everything it points to (strings, buttons, the flag) outlive the call.
    match unsafe { TaskDialogIndirect(&config, Some(&mut chosen), None, None) } {
        Ok(()) => chosen == PRIMARY,
        Err(e) => {
            log::warn!("cannot show the fallback dialog, using the plain message box: {e}");
            plain_message_box(owner, text, buttons, stop)
        }
    }
}

/// The last resort: a message box, whose buttons the system words (Yes/No or OK/Cancel).
fn plain_message_box(owner: HWND, text: &str, buttons: Buttons, stop: Option<&Arc<AtomicBool>>) -> bool {
    if stop.is_some_and(|stop| stop.load(Ordering::SeqCst)) {
        return false;
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strings::{Key, Lang};

    #[test]
    fn the_fallback_dialog_closes_on_its_timer_once_the_run_is_stopped() {
        let stop = AtomicBool::new(false);
        let tick = TDN_TIMER.0 as u32;
        assert!(!withdrawn_on_tick(tick, &stop));
        stop.store(true, Ordering::SeqCst);
        assert!(withdrawn_on_tick(tick, &stop));
        assert!(!withdrawn_on_tick(tick + 1, &stop), "only the timer asks");
    }

    #[test]
    fn the_fallback_asks_to_delete_with_the_words_of_the_main_dialog_and_delete_first() {
        strings::set_language(Lang::En);
        let [primary, secondary] = crate::confirm::label_keys(Buttons::DeleteKeep);
        assert!(matches!((primary, secondary), (Key::TranslationDeleteModel, Key::TranslationKeepModel)));
        assert_ne!(strings::text(primary), strings::text(secondary));
        assert_eq!(PRIMARY, 101, "the default button is the first one");
    }
}
