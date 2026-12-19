//! The native child windows (buttons, check boxes, progress) that sit under the composition layer.

use windows::Win32::UI::WindowsAndMessaging::*;
use super::accessibility;
use super::wndproc::pixels;
use super::wndproc::child_proc;
use lanterna_kit::util::wide;
use windows::Win32::Foundation::{HINSTANCE, HWND, WPARAM};
use windows::Win32::UI::Controls::{PBM_SETPOS, PROGRESS_CLASSW, WC_BUTTONW, WC_STATICW};
use windows::Win32::UI::Shell::SetWindowSubclass;
use windows::core::{Error, PCWSTR};
use super::super::view::{Item, Kind};

pub(crate) struct Child {
    pub(crate) item: Item,
    pub(crate) hwnd: HWND,
}

impl Child {
    pub(crate) fn create(
        parent: HWND,
        instance: HINSTANCE,
        item: &Item,
        scale: f32,
    ) -> windows::core::Result<Self> {
        let (class, flags) = match item.kind {
            Kind::Text => (WC_STATICW, 0), // SS_LEFT
            Kind::Progress(_) => (PROGRESS_CLASSW, 0),
            Kind::Toggle(_) => (WC_BUTTONW, BS_CHECKBOX),
            Kind::Button | Kind::Arrow | Kind::Value => (WC_BUTTONW, BS_PUSHBUTTON),
        };
        let mut style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE(flags as u32);
        if item.tab_stop() {
            style |= WS_TABSTOP;
        }
        let label = wide(&item.name);
        let [x, y, w, h] = pixels(item, scale);
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                PCWSTR(label.as_ptr()),
                style,
                x,
                y,
                w,
                h,
                Some(parent),
                None,
                Some(instance),
                None,
            )?
        };
        if !unsafe { SetWindowSubclass(hwnd, Some(child_proc), 1, parent.0 as usize) }.as_bool() {
            return Err(Error::from_thread());
        }
        let child = Self {
            item: item.clone(),
            hwnd,
        };
        child.update_value(item.kind);
        Ok(child)
    }

    pub(crate) fn sync(
        &mut self,
        item: &Item,
        scale: f32,
        changes: &mut Vec<accessibility::Change>,
    ) -> windows::core::Result<()> {
        let old = &self.item;
        let [x, y, w, h] = pixels(item, scale);
        // Child positions must also be reapplied when only the monitor DPI changes.
        unsafe {
            SetWindowPos(self.hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE)?;
            if old.name != item.name {
                let name = wide(&item.name);
                SetWindowTextW(self.hwnd, PCWSTR(name.as_ptr()))?;
            }
        }
        self.update_value(item.kind);
        let hwnd = self.hwnd;
        if old.name != item.name {
            if matches!(item.kind, Kind::Value) {
                changes.push(accessibility::Change::Value {
                    hwnd,
                    old: old.name.clone(),
                    new: item.name.clone(),
                });
            }
            // For the language control the name is the label of the setting, in the new language.
            changes.push(accessibility::Change::Name { hwnd });
        }
        if let (Kind::Toggle(before), Kind::Toggle(after)) = (old.kind, item.kind)
            && before != after
        {
            changes.push(accessibility::Change::Toggle { hwnd, on: after });
        }
        self.item = item.clone();
        Ok(())
    }

    fn update_value(&self, kind: Kind) {
        unsafe {
            match kind {
                Kind::Toggle(on) => {
                    SendMessageW(self.hwnd, BM_SETCHECK, Some(WPARAM(usize::from(on))), None)
                }
                Kind::Progress(Some(fraction)) => SendMessageW(
                    self.hwnd,
                    PBM_SETPOS,
                    Some(WPARAM((fraction * 100.0).round() as usize)),
                    None,
                ),
                _ => return,
            };
        }
    }
}
