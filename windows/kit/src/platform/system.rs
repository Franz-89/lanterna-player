//! Fixed locations and names shared by the player and Setup: the Windows system tools and the
//! firewall rule the player adds for casting.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Name of the inbound firewall rule the player adds for casting to a TV and Setup's uninstall
/// removes. Kept as one value so the two cannot drift.
pub const FIREWALL_RULE_NAME: &str = "Lanterna (trasmissione alla TV)";

/// The `System32` folder of the Windows installation, as Windows reports it. The environment is
/// not trusted for this: programs from here are started elevated. Only when the call fails does it
/// fall back to `SystemRoot` and then to `C:\Windows\System32`.
pub fn system32() -> PathBuf {
    let mut buffer = [0u16; 260];
    // SAFETY: the buffer is valid for the length passed.
    let length = unsafe {
        windows::Win32::System::SystemInformation::GetSystemDirectoryW(Some(&mut buffer))
    } as usize;
    if length > 0 && length < buffer.len() {
        return PathBuf::from(String::from_utf16_lossy(&buffer[..length]));
    }
    system32_in(std::env::var_os("SystemRoot").as_deref())
}

fn system32_in(root: Option<&OsStr>) -> PathBuf {
    Path::new(root.unwrap_or(OsStr::new("C:\\Windows"))).join("System32")
}

/// A system tool by full path. A program started by bare name can be picked up from the current
/// folder first, which a hostile download folder could use.
pub fn system_tool(name: &str) -> PathBuf {
    system32().join(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_come_from_system32_of_the_windows_folder() {
        assert_eq!(
            system32_in(Some(OsStr::new("D:\\Win"))),
            Path::new("D:\\Win").join("System32")
        );
        assert_eq!(system32_in(None), Path::new("C:\\Windows").join("System32"));
    }
}
