//! Entry points: showing the dialog modally, with a check box, or withdrawn by a stop flag.

use super::{DialogInput, Reply, show_dialog};
use crate::dialogs::Buttons;
#[cfg(debug_assertions)]
use crate::platform::util::wide;
use lanterna_kit::platform::com::Apartment;
use lanterna_kit::strings::{self, Key};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use windows::Win32::Foundation::HWND;
#[cfg(debug_assertions)]
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Com::COINIT_APARTMENTTHREADED;
#[cfg(debug_assertions)]
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
#[cfg(debug_assertions)]
use windows::Win32::UI::WindowsAndMessaging::*;
#[cfg(debug_assertions)]
use windows::core::{PCWSTR, w};

/// Shows `text` with two buttons over `owner`, and returns true for OK or Yes. Blocks the calling
/// thread, which must not be the one that owns `owner`'s message loop. An `Err` means that the
/// dialog could not be shown at all.
pub fn show(owner: HWND, text: &str, buttons: Buttons) -> windows::core::Result<bool> {
    show_unless(owner, text, buttons, None)
}

/// Like [`show`], for a question that belongs to a run: it is not shown when `withdrawn` is already set,
/// and it closes (as if dismissed) within a quarter of a second after it is set.
pub fn show_unless(
    owner: HWND,
    text: &str,
    buttons: Buttons,
    withdrawn: Option<Arc<AtomicBool>>,
) -> windows::core::Result<bool> {
    show_modal(owner, text, buttons, DialogInput::None, withdrawn).map(|reply| reply.accepted)
}

/// Like [`show`], with an initially unticked check box. Returns whether the primary button was
/// chosen and whether the box was ticked when the dialog closed.
/// Like [`show_unless`], `withdrawn` closes it (as if dismissed) when it is set.
pub fn show_with_check(
    owner: HWND,
    text: &str,
    buttons: Buttons,
    check: &str,
    withdrawn: Option<Arc<AtomicBool>>,
) -> windows::core::Result<(bool, bool)> {
    show_modal(owner, text, buttons, DialogInput::Check(check), withdrawn)
        .map(|reply| (reply.accepted, reply.ticked))
}

/// Like [`show_unless`], returning which button was pressed (0 primary, 1 secondary), `None` when
/// the dialog was dismissed or withdrawn.
pub fn show_choice(
    owner: HWND,
    text: &str,
    buttons: Buttons,
    withdrawn: Option<Arc<AtomicBool>>,
) -> windows::core::Result<Option<usize>> {
    show_modal(owner, text, buttons, DialogInput::None, withdrawn).map(|reply| reply.chosen)
}

pub(crate) fn address(owner: HWND) -> windows::core::Result<Option<String>> {
    show_modal(
        owner,
        strings::text(Key::AddressPrompt),
        Buttons::OpenAddress,
        DialogInput::Address,
        None,
    )
    .map(|reply| reply.address)
}

fn show_modal(
    owner: HWND,
    text: &str,
    buttons: Buttons,
    input: DialogInput<'_>,
    withdrawn: Option<Arc<AtomicBool>>,
) -> windows::core::Result<Reply> {
    // COM is initialised for this thread, and released after every object created here.
    let apartment = Apartment::enter_best_effort(COINIT_APARTMENTTHREADED);
    let result = show_dialog(owner, text, buttons, input, withdrawn);
    drop(apartment);
    result
}

/// Shows the dialogs without the conditions that normally lead to them, over a window of its own:
/// `lanterna.exe --debug-ask [--debug-lang <code>]`. The title of that window tells each answer.
#[cfg(debug_assertions)]
pub fn debug_show() {
    use windows::Win32::System::Threading::GetCurrentThreadId;

    // SAFETY: a plain window of the system STATIC class stands for the player's window; the
    // answers come from a worker thread, as they do for the casting code.
    unsafe {
        let Ok(module) = GetModuleHandleW(None) else {
            return;
        };
        let Ok(owner) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            w!("Dialog check"),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            200,
            150,
            640,
            400,
            None,
            None,
            Some(module.into()),
            None,
        ) else {
            return;
        };
        let (raw, thread) = (owner.0 as isize, GetCurrentThreadId());
        let worker = std::thread::spawn(move || {
            let owner = HWND(raw as *mut _);
            let long = "A longer message that has to wrap over several lines, with a path that cannot break \
                C:\\Users\\Someone\\Videos\\A-very-long-folder-name-without-any-space\\and-a-file-name.mkv, and then more \
                text to check the height of the window and the placement of the buttons below it.";
            let cases = [
                (
                    "firewall",
                    strings::text(Key::CastFirewallExplain),
                    Buttons::OkCancel,
                ),
                (
                    "network",
                    strings::text(Key::CastPublicNetwork),
                    Buttons::YesNo,
                ),
                (
                    "download",
                    strings::text(Key::SpeechConfirmDownload),
                    Buttons::Download,
                ),
                ("long", long, Buttons::OkCancel),
            ];
            for (name, text, buttons) in cases {
                let answer = show(owner, text, buttons);
                let title = wide(&format!("Dialog check: {name} = {answer:?}"));
                let _ = SetWindowTextW(owner, PCWSTR(title.as_ptr()));
            }
            let source = strings::language_name("en").unwrap_or("English");
            let target = strings::language_name("it").unwrap_or("Italian");
            let text = strings::text_with(
                Key::TranslateAskText,
                &[("source", source), ("target", target)],
            );
            crate::dialogs::ask_with_check(
                owner,
                &text,
                Buttons::Translate,
                strings::text(Key::TranslateAskNever),
                None,
            );
            let _ = PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0));
        });
        let mut msg = MSG::default();
        // -1 is an error, not a message: stop instead of spinning.
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let _ = worker.join();
        let _ = DestroyWindow(owner);
    }
}
