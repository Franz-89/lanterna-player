//! What the speech runs need from the system they run on: a server that cannot outlive the program,
//! a tool started without a window, the facts of the hardware, where the translation may run and the
//! unpacking of a downloaded engine. Every program that runs them gives a
//! [`Platform`](super::platform::Platform) that calls these, one implementation per system.

#[cfg(all(unix, not(target_os = "macos")))]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(all(unix, not(target_os = "macos")))]
pub use self::linux::*;
#[cfg(target_os = "macos")]
pub use self::macos::*;
#[cfg(windows)]
pub use self::windows::*;
