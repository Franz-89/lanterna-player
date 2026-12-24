//! The native popup menu: dark menus, filling the HMENU and showing it.

use super::{Action, Entry, entry_text};
use crate::platform::util::wide;
use lanterna_core::menu::ItemKind;
use std::sync::Once;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    CreatePopupMenu, DestroyMenu, HMENU, InsertMenuItemW, MENUITEMINFOW, MFS_CHECKED, MFS_DISABLED,
    MFT_RADIOCHECK, MFT_SEPARATOR, MFT_STRING, MIIM_FTYPE, MIIM_ID, MIIM_STATE, MIIM_STRING,
    MIIM_SUBMENU, PostMessageW, SetForegroundWindow, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD,
    TPM_RIGHTALIGN, TPM_RIGHTBUTTON, TPM_TOPALIGN, TPMPARAMS, TrackPopupMenuEx, WM_NULL,
};
use windows::core::{PCSTR, PWSTR, w};

/// Which popup menu to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuKind {
    Context,
    Cast,
    /// Only the languages the speech can be in.
    SpokenLanguage,
    /// Only the languages a transcript can be translated into.
    TranscriptLanguage,
}

impl MenuKind {
    /// A choice of the transcript panel, about the file it shows.
    pub(crate) fn of_panel(self) -> bool {
        matches!(
            self,
            MenuKind::SpokenLanguage | MenuKind::TranscriptLanguage
        )
    }
}

/// Where the menu opens.
#[derive(Debug, Clone, Copy)]
pub struct Anchor {
    /// Screen position of the pointer or of the corner the menu grows from.
    pub x: i32,
    pub y: i32,
    /// When set, the menu opens above `(x, y)` and avoids this screen rectangle.
    pub avoid: Option<RECT>,
    /// Right-align above the button (false aligns left edge with `x`).
    pub align_right: bool,
    pub kind: MenuKind,
}

/// `&` starts a mnemonic in menu strings: double it so track titles show literally.
pub(crate) fn menu_text(label: &str) -> String {
    label.replace('&', "&&")
}

fn insert(menu: HMENU, position: u32, info: &MENUITEMINFOW) {
    // SAFETY: `info` is fully initialised and its string outlives the call.
    unsafe {
        let _ = InsertMenuItemW(menu, position, true, info);
    }
}

fn fill(menu: HMENU, entries: &[Entry], actions: &mut Vec<Action>) {
    for (position, entry) in entries.iter().enumerate() {
        let size = std::mem::size_of::<MENUITEMINFOW>() as u32;
        match entry {
            Entry::Separator => {
                let info = MENUITEMINFOW {
                    cbSize: size,
                    fMask: MIIM_FTYPE,
                    fType: MFT_SEPARATOR,
                    ..Default::default()
                };
                insert(menu, position as u32, &info);
            }
            Entry::Item {
                action,
                label,
                detail,
                keys,
                kind,
                checked,
                enabled,
            } => {
                actions.push(action.clone());
                let mut text = wide(&menu_text(&entry_text(label, detail.as_deref(), keys)));
                let mut state = windows::Win32::UI::WindowsAndMessaging::MENU_ITEM_STATE(0);
                if *checked {
                    state |= MFS_CHECKED;
                }
                if !*enabled {
                    state |= MFS_DISABLED;
                }
                let info = MENUITEMINFOW {
                    cbSize: size,
                    fMask: MIIM_FTYPE | MIIM_ID | MIIM_STATE | MIIM_STRING,
                    fType: if *kind == ItemKind::Radio {
                        MFT_STRING | MFT_RADIOCHECK
                    } else {
                        MFT_STRING
                    },
                    fState: state,
                    wID: actions.len() as u32,
                    dwTypeData: PWSTR(text.as_mut_ptr()),
                    ..Default::default()
                };
                insert(menu, position as u32, &info);
            }
            Entry::Submenu {
                label,
                keys,
                enabled,
                items,
            } => {
                // SAFETY: creating a popup menu that the parent owns from now on.
                let Ok(sub) = (unsafe { CreatePopupMenu() }) else {
                    continue;
                };
                fill(sub, items, actions);
                let mut text = wide(&menu_text(&entry_text(label, None, keys)));
                let info = MENUITEMINFOW {
                    cbSize: size,
                    fMask: MIIM_FTYPE | MIIM_STATE | MIIM_STRING | MIIM_SUBMENU,
                    fType: MFT_STRING,
                    fState: if *enabled {
                        windows::Win32::UI::WindowsAndMessaging::MENU_ITEM_STATE(0)
                    } else {
                        MFS_DISABLED
                    },
                    hSubMenu: sub,
                    dwTypeData: PWSTR(text.as_mut_ptr()),
                    ..Default::default()
                };
                insert(menu, position as u32, &info);
            }
        }
    }
}

/// Windows build number, 0 when it cannot be read.
fn windows_build() -> u32 {
    type RtlGetVersion = unsafe extern "system" fn(*mut OSVERSIONINFOW) -> i32;
    // SAFETY: ntdll is always loaded; the function has the documented signature.
    unsafe {
        let Ok(ntdll) = GetModuleHandleW(w!("ntdll.dll")) else {
            return 0;
        };
        let Some(f) = GetProcAddress(ntdll, PCSTR(c"RtlGetVersion".as_ptr().cast())) else {
            return 0;
        };
        let f: RtlGetVersion = std::mem::transmute(f);
        let mut v = OSVERSIONINFOW {
            dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
            ..Default::default()
        };
        if f(&mut v) == 0 { v.dwBuildNumber } else { 0 }
    }
}

/// Switches the process's popup menus to the dark theme (`SetPreferredAppMode(ForceDark)` and
/// `FlushMenuThemes`, ordinals 135 and 136 of `uxtheme.dll`, Windows 10 1903 and later). Any
/// failure leaves the menus light.
fn enable_dark_menus() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        if windows_build() < 18362 {
            return;
        }
        // SAFETY: both ordinals have been stable since 1903; the signatures are `int(int)` and `void()`.
        unsafe {
            let Ok(ux) = LoadLibraryW(w!("uxtheme.dll")) else {
                return;
            };
            let set = GetProcAddress(ux, PCSTR(135usize as *const u8));
            let flush = GetProcAddress(ux, PCSTR(136usize as *const u8));
            if let (Some(set), Some(flush)) = (set, flush) {
                let set: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set);
                let flush: unsafe extern "system" fn() = std::mem::transmute(flush);
                set(2); // ForceDark
                flush();
            }
        }
    });
}

/// Shows the menu and returns the chosen action. Runs the menu's modal loop: call it without
/// holding the application state.
pub fn show(hwnd: HWND, entries: &[Entry], anchor: Anchor) -> Option<Action> {
    enable_dark_menus();
    // SAFETY: the menu is created, shown and destroyed here; every pointer outlives the calls.
    unsafe {
        let root = CreatePopupMenu().ok()?;
        let mut actions = Vec::new();
        fill(root, entries, &mut actions);
        let _ = SetForegroundWindow(hwnd);
        let mut flags = TPM_RETURNCMD | TPM_RIGHTBUTTON;
        let mut params = TPMPARAMS {
            cbSize: std::mem::size_of::<TPMPARAMS>() as u32,
            ..Default::default()
        };
        let exclude = match anchor.avoid {
            Some(r) => {
                flags |= if anchor.align_right {
                    TPM_RIGHTALIGN
                } else {
                    TPM_LEFTALIGN
                } | TPM_BOTTOMALIGN;
                params.rcExclude = r;
                Some(&raw const params)
            }
            None => {
                flags |= TPM_LEFTALIGN | TPM_TOPALIGN;
                None
            }
        };
        let id = TrackPopupMenuEx(root, flags.0, anchor.x, anchor.y, hwnd, exclude).0;
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(root);
        let _ = SetFocus(Some(hwnd));
        usize::try_from(id)
            .ok()
            .and_then(|i| i.checked_sub(1))
            .and_then(|i| actions.into_iter().nth(i))
    }
}
