//! Server-side providers for the window-backed controls drawn by Direct2D.

#![allow(
    non_upper_case_globals,
    reason = "Use the Windows SDK names for UI Automation constants"
)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use lanterna_kit::strings::{Key, text_in};
use lanterna_kit::uia::{null, options, unavailable};
use windows::Win32::Foundation::{E_ACCESSDENIED, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows::Win32::UI::WindowsAndMessaging::{BM_CLICK, PostMessageW};
use windows::core::{
    BOOL, BSTR, ComObject, Error, IUnknown, IUnknownImpl, PCWSTR, Result, implement,
};

use super::{Item, Kind, with_ui};

thread_local! {
    /// One provider for each child, so a client that keeps it can be disconnected when the child goes.
    static PROVIDERS: RefCell<HashMap<isize, ComObject<Provider>>> = RefCell::new(HashMap::new());
}

/// Providers read the state of the UI thread, so they are not agile: COM calls them on the
/// single-threaded apartment of the window and never on a thread of its own.
#[implement(
    IRawElementProviderSimple,
    IInvokeProvider,
    IToggleProvider,
    IValueProvider,
    IRangeValueProvider,
    Agile = false
)]
struct Provider {
    hwnd: isize,
    valid: AtomicBool,
}

impl Provider_Impl {
    fn hwnd(&self) -> HWND {
        HWND(self.hwnd as *mut _)
    }

    fn info(&self) -> Result<(Item, lanterna_kit::strings::Lang)> {
        if !self.valid.load(Ordering::SeqCst) {
            return Err(unavailable());
        }
        with_ui(|ui| {
            ui.children
                .iter()
                .find(|child| child.hwnd == self.hwnd())
                .map(|child| (child.item.clone(), ui.setup.lang))
        })
        .flatten()
        .ok_or_else(unavailable)
    }

    fn click(&self) -> Result<()> {
        // The native button delivers the same command as mouse or Space activation.
        unsafe { PostMessageW(Some(self.hwnd()), BM_CLICK, WPARAM(0), LPARAM(0)) }
    }
}

impl IRawElementProviderSimple_Impl for Provider_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(options())
    }

    fn GetPatternProvider(&self, pattern: UIA_PATTERN_ID) -> Result<IUnknown> {
        match (self.info()?.0.kind, pattern) {
            (Kind::Button | Kind::Arrow, UIA_InvokePatternId) => {
                Ok(self.to_interface::<IInvokeProvider>().into())
            }
            (Kind::Toggle(_), UIA_TogglePatternId) => {
                Ok(self.to_interface::<IToggleProvider>().into())
            }
            (Kind::Value, UIA_ValuePatternId) => Ok(self.to_interface::<IValueProvider>().into()),
            (Kind::Progress(Some(_)), UIA_RangeValuePatternId) => {
                Ok(self.to_interface::<IRangeValueProvider>().into())
            }
            _ => null(),
        }
    }

    fn GetPropertyValue(&self, property: UIA_PROPERTY_ID) -> Result<VARIANT> {
        let (item, lang) = self.info()?;
        Ok(match property {
            UIA_NamePropertyId => VARIANT::from(if matches!(item.kind, Kind::Value) {
                text_in(lang, Key::SettingUiLanguage)
            } else {
                &item.name
            }),
            UIA_ControlTypePropertyId => VARIANT::from(
                match item.kind {
                    Kind::Button | Kind::Arrow => UIA_ButtonControlTypeId,
                    Kind::Toggle(_) => UIA_CheckBoxControlTypeId,
                    Kind::Value => UIA_SpinnerControlTypeId,
                    Kind::Text => UIA_TextControlTypeId,
                    Kind::Progress(_) => UIA_ProgressBarControlTypeId,
                }
                .0,
            ),
            UIA_IsEnabledPropertyId
            | UIA_IsControlElementPropertyId
            | UIA_IsContentElementPropertyId => VARIANT::from(true),
            UIA_IsKeyboardFocusablePropertyId => {
                VARIANT::from(item.tab_stop() || matches!(item.kind, Kind::Arrow))
            }
            UIA_HasKeyboardFocusPropertyId => VARIANT::from(unsafe { GetFocus() } == self.hwnd()),
            UIA_FrameworkIdPropertyId => VARIANT::from("Lanterna"),
            _ => VARIANT::default(),
        })
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        unsafe { UiaHostProviderFromHwnd(self.hwnd()) }
    }
}

impl IInvokeProvider_Impl for Provider_Impl {
    fn Invoke(&self) -> Result<()> {
        match self.info()?.0.kind {
            Kind::Arrow | Kind::Button => self.click(),
            _ => Err(unavailable()),
        }
    }
}

impl IToggleProvider_Impl for Provider_Impl {
    fn Toggle(&self) -> Result<()> {
        match self.info()?.0.kind {
            Kind::Toggle(_) => self.click(),
            _ => Err(unavailable()),
        }
    }

    fn ToggleState(&self) -> Result<ToggleState> {
        match self.info()?.0.kind {
            Kind::Toggle(true) => Ok(ToggleState_On),
            Kind::Toggle(false) => Ok(ToggleState_Off),
            _ => Err(unavailable()),
        }
    }
}

impl IValueProvider_Impl for Provider_Impl {
    fn SetValue(&self, _: &PCWSTR) -> Result<()> {
        Err(Error::from_hresult(E_ACCESSDENIED))
    }

    fn Value(&self) -> Result<BSTR> {
        let (item, _) = self.info()?;
        Ok(BSTR::from(item.name))
    }

    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok(true.into())
    }
}

impl IRangeValueProvider_Impl for Provider_Impl {
    fn SetValue(&self, _: f64) -> Result<()> {
        Err(Error::from_hresult(E_ACCESSDENIED))
    }

    fn Value(&self) -> Result<f64> {
        match self.info()?.0.kind {
            Kind::Progress(Some(fraction)) => Ok(f64::from(fraction) * 100.0),
            _ => Err(unavailable()),
        }
    }

    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok(true.into())
    }
    fn Maximum(&self) -> Result<f64> {
        Ok(100.0)
    }
    fn Minimum(&self) -> Result<f64> {
        Ok(0.0)
    }
    fn LargeChange(&self) -> Result<f64> {
        Ok(f64::NAN)
    }
    fn SmallChange(&self) -> Result<f64> {
        Ok(f64::NAN)
    }
}

fn provider_for(hwnd: HWND) -> IRawElementProviderSimple {
    PROVIDERS.with(|providers| {
        providers
            .borrow_mut()
            .entry(hwnd.0 as isize)
            .or_insert_with(|| {
                ComObject::new(Provider {
                    hwnd: hwnd.0 as isize,
                    valid: AtomicBool::new(true),
                })
            })
            .to_interface()
    })
}

pub(super) fn answer(hwnd: HWND, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    if lp.0 as i32 != UiaRootObjectId {
        return None;
    }
    let provider = provider_for(hwnd);
    Some(unsafe { UiaReturnRawElementProvider(hwnd, wp, lp, &provider) })
}

/// Ends the provider of a control that is being destroyed: calls fail from now on and clients
/// that still hold it are disconnected.
pub(super) fn disconnect(hwnd: HWND) {
    let gone = PROVIDERS.with(|providers| providers.borrow_mut().remove(&(hwnd.0 as isize)));
    if let Some(provider) = gone {
        provider.valid.store(false, Ordering::SeqCst);
        let simple: IRawElementProviderSimple = provider.to_interface();
        let _ = unsafe { UiaDisconnectProvider(&simple) };
    }
    unsafe {
        UiaReturnRawElementProvider(
            hwnd,
            WPARAM(0),
            LPARAM(0),
            None::<&IRawElementProviderSimple>,
        );
    }
}

/// A change that clients of UI Automation have to hear about, raised once the UI state is not borrowed.
pub(super) enum Change {
    Value { hwnd: HWND, old: String, new: String },
    Name { hwnd: HWND },
    Toggle { hwnd: HWND, on: bool },
    Announce { hwnd: HWND, text: String },
}

pub(super) fn raise(change: Change) {
    if !unsafe { UiaClientsAreListening() }.as_bool() {
        return;
    }
    match change {
        Change::Value { hwnd, old, new } => {
            let _ = unsafe {
                UiaRaiseAutomationPropertyChangedEvent(
                    &provider_for(hwnd),
                    UIA_ValueValuePropertyId,
                    &VARIANT::from(old.as_str()),
                    &VARIANT::from(new.as_str()),
                )
            };
        }
        Change::Name { hwnd } => {
            let provider = provider_for(hwnd);
            if let Some(name) = with_ui(|ui| {
                ui.children
                    .iter()
                    .find(|child| child.hwnd == hwnd)
                    .map(|child| match child.item.kind {
                        Kind::Value => text_in(ui.setup.lang, Key::SettingUiLanguage).to_owned(),
                        _ => child.item.name.clone(),
                    })
            })
            .flatten()
            {
                let _ = unsafe {
                    UiaRaiseAutomationPropertyChangedEvent(
                        &provider,
                        UIA_NamePropertyId,
                        &VARIANT::default(),
                        &VARIANT::from(name.as_str()),
                    )
                };
            }
        }
        Change::Toggle { hwnd, on } => {
            let state = if on { ToggleState_On } else { ToggleState_Off };
            let _ = unsafe {
                UiaRaiseAutomationPropertyChangedEvent(
                    &provider_for(hwnd),
                    UIA_ToggleToggleStatePropertyId,
                    &VARIANT::default(),
                    &VARIANT::from(state.0),
                )
            };
        }
        Change::Announce { hwnd, text } => {
            let _ = unsafe {
                UiaRaiseNotificationEvent(
                    &provider_for(hwnd),
                    NotificationKind_ActionCompleted,
                    NotificationProcessing_ImportantMostRecent,
                    &BSTR::from(text),
                    &BSTR::from("LanternaSetupPage"),
                )
            };
        }
    }
}
