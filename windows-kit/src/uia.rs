//! Common return values and threading options for Lanterna's UI Automation providers.

use windows::Win32::UI::Accessibility::{
    ProviderOptions, ProviderOptions_ServerSideProvider, ProviderOptions_UseComThreading,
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
