//! Common return values and threading options for Lanterna's UI Automation providers.

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Accessibility::{
    IRawElementProviderSimple, ProviderOptions, ProviderOptions_ServerSideProvider,
    ProviderOptions_UseComThreading, UiaClientsAreListening, UiaReturnRawElementProvider,
    UiaRootObjectId,
};
use windows::core::{Error, HRESULT, Result};

pub fn options() -> ProviderOptions {
    ProviderOptions(ProviderOptions_ServerSideProvider.0 | ProviderOptions_UseComThreading.0)
}

/// A null provider return value, represented by S_OK with a null pointer.
pub fn null<T>() -> Result<T> {
    Err(Error::empty())
}

/// UIA_E_ELEMENTNOTAVAILABLE.
pub fn unavailable() -> Error {
    Error::from_hresult(HRESULT(0x8004_0201u32 as i32))
}

/// Answers `WM_GETOBJECT` for the UI Automation root object with the provider `provider` makes; `None` for
/// any other object. The provider is only created for the root object.
pub fn answer_root(
    hwnd: HWND,
    wparam: WPARAM,
    lparam: LPARAM,
    provider: impl FnOnce() -> IRawElementProviderSimple,
) -> Option<LRESULT> {
    if lparam.0 as i32 != UiaRootObjectId {
        return None;
    }
    let provider = provider();
    // SAFETY: the provider outlives the call; UI Automation takes its own reference.
    Some(unsafe { UiaReturnRawElementProvider(hwnd, wparam, lparam, &provider) })
}

/// Whether any UI Automation client is listening, so callers can skip work that only feeds events.
pub fn clients_are_listening() -> bool {
    // SAFETY: plain query.
    unsafe { UiaClientsAreListening() }.as_bool()
}
