//! Opens the folder of a file with that file selected.

use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;

use lanterna_kit::platform::com::Apartment;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoTaskMemFree};
use windows::Win32::UI::Shell::{SHOpenFolderAndSelectItems, SHParseDisplayName};
use windows::core::PCWSTR;

/// Returns at once: the shell, which needs COM, is asked on a thread of its own. The path is handed
/// over as it is, never as part of a command line.
pub fn show_in_folder(file: PathBuf) {
    let spawned = std::thread::Builder::new()
        .name("lanterna-show-in-folder".into())
        .spawn(move || {
            if let Err(e) = show(&file) {
                log::warn!("cannot show the folder of a file: {e}");
            }
        });
    if let Err(e) = spawned {
        log::warn!("cannot start the thread that opens a folder: {e}");
    }
}

fn show(file: &std::path::Path) -> windows::core::Result<()> {
    let name: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: COM is initialised for this thread; the name is NUL terminated and outlives the call,
    // and the item list the shell allocates is freed once.
    unsafe {
        let apartment = Apartment::enter_best_effort(COINIT_APARTMENTTHREADED);
        let result = (|| {
            let mut item = std::ptr::null_mut();
            SHParseDisplayName(PCWSTR(name.as_ptr()), None, &mut item, 0, None)?;
            // With no child named, the folder of the item is opened and the item selected.
            let opened = SHOpenFolderAndSelectItems(item, None, 0);
            CoTaskMemFree(Some(item.cast_const().cast()));
            opened
        })();
        drop(apartment);
        result
    }
}
