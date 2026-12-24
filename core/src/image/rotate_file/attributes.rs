//! What the copy of a photo must carry over from the original before a rename puts it in the
//! original's place: a fresh file has no extended attributes (Finder tags, where-from), no ACL, the
//! owner of the process and, on macOS, a creation date of today. Windows does this itself
//! (`ReplaceFileW`).
//!
//! Anything that cannot be kept ends in a refusal: the original stays and the copy is removed by the
//! caller. Afterwards the modification time is set to now (a backup has to see the change) and the
//! file is flushed again.

use std::fs::OpenOptions;
use std::path::Path;
use std::time::SystemTime;

use super::SaveError;

pub(super) fn carry_over(original: &Path, temporary: &Path) -> Result<(), SaveError> {
    platform::copy(original, temporary)?;
    let file = OpenOptions::new().write(true).open(temporary)?;
    file.set_modified(SystemTime::now())?;
    file.sync_all()?;
    Ok(())
}

#[cfg(target_os = "linux")]
mod platform {
    use std::fs;
    use std::os::unix::fs::MetadataExt;
    use std::path::Path;

    use rustix::fs::{Gid, Uid, XattrFlags, chown, getxattr, listxattr, setxattr};
    use rustix::io::Errno;

    use super::SaveError;

    fn refuse(_: Errno) -> SaveError {
        SaveError::Refused("an attribute of the file cannot be kept")
    }

    /// The owner and group, and every extended attribute (POSIX ACLs are some of them). Only the
    /// `security.*` ones the kernel refuses to set are let go: it labels the copy itself.
    pub(super) fn copy(original: &Path, temporary: &Path) -> Result<(), SaveError> {
        let (from, to) = (fs::metadata(original)?, fs::metadata(temporary)?);
        if (from.uid(), from.gid()) != (to.uid(), to.gid()) {
            chown(
                temporary,
                Some(Uid::from_raw(from.uid())),
                Some(Gid::from_raw(from.gid())),
            )
            .map_err(refuse)?;
        }
        // The names are NUL-separated; a list that grows between the calls is asked for again.
        let mut names = Vec::new();
        for _ in 0..4 {
            let wanted = match rustix::fs::listxattr_query(original) {
                Ok(0) => return Ok(()),
                Ok(n) => n,
                Err(Errno::NOTSUP) => return Ok(()),
                Err(e) => return Err(refuse(e)),
            };
            let mut buffer = vec![0u8; wanted];
            match listxattr(original, &mut buffer[..]) {
                Ok(len) => {
                    buffer.truncate(len);
                    names = buffer;
                    break;
                }
                Err(Errno::RANGE) => continue,
                Err(e) => return Err(refuse(e)),
            }
        }
        for name in names.split(|b| *b == 0).filter(|n| !n.is_empty()) {
            let name = std::ffi::CString::new(name)
                .map_err(|_| SaveError::Refused("an attribute of the file cannot be kept"))?;
            let value = read_value(original, &name)?;
            let kernel_labels = name.to_bytes().starts_with(b"security.");
            match setxattr(temporary, &name, &value, XattrFlags::empty()) {
                Ok(()) => {}
                Err(Errno::PERM | Errno::ACCESS | Errno::NOTSUP) if kernel_labels => {}
                Err(e) => return Err(refuse(e)),
            }
        }
        Ok(())
    }

    fn read_value(path: &Path, name: &std::ffi::CStr) -> Result<Vec<u8>, SaveError> {
        for _ in 0..4 {
            let wanted = rustix::fs::getxattr_query(path, name).map_err(refuse)?;
            let mut value = vec![0u8; wanted];
            match getxattr(path, name, &mut value[..]) {
                Ok(len) => {
                    value.truncate(len);
                    return Ok(value);
                }
                Err(Errno::RANGE) => continue,
                Err(e) => return Err(refuse(e)),
            }
        }
        Err(SaveError::Refused(
            "an attribute of the file keeps changing",
        ))
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use std::ffi::{CString, c_char, c_int, c_void};
    use std::fs;
    use std::os::macos::fs::MetadataExt;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;
    use std::time::UNIX_EPOCH;

    use super::SaveError;

    const COPYFILE_ACL: u32 = 1 << 0;
    const COPYFILE_STAT: u32 = 1 << 1;
    const COPYFILE_XATTR: u32 = 1 << 2;
    /// `UF_IMMUTABLE` ("Locked" in Finder), `UF_APPEND` and the two of the system.
    const LOCKED_FLAGS: u32 = 0x0002 | 0x0004 | 0x0002_0000 | 0x0004_0000;
    const ATTR_BIT_MAP_COUNT: u16 = 5;
    const ATTR_CMN_CRTIME: u32 = 0x0000_0200;

    #[repr(C)]
    struct AttrList {
        bitmapcount: u16,
        reserved: u16,
        commonattr: u32,
        volattr: u32,
        dirattr: u32,
        fileattr: u32,
        forkattr: u32,
    }

    #[repr(C)]
    struct TimeSpec {
        sec: i64,
        nsec: i64,
    }

    #[allow(unsafe_code)]
    unsafe extern "C" {
        fn copyfile(
            from: *const c_char,
            to: *const c_char,
            state: *mut c_void,
            flags: u32,
        ) -> c_int;
        fn setattrlist(
            path: *const c_char,
            list: *mut AttrList,
            buffer: *mut c_void,
            size: usize,
            options: u32,
        ) -> c_int;
    }

    fn cstring(path: &Path) -> Result<CString, SaveError> {
        CString::new(path.as_os_str().as_bytes())
            .map_err(|_| SaveError::Refused("a path has a NUL in it"))
    }

    /// The ACL, extended attributes, owner and mode through `copyfile` (no data: the copy has its
    /// own), then the creation date, which `copyfile` does not carry. A locked file is refused before
    /// that: `copyfile` would lock the copy too, and nobody could finish or remove it.
    #[allow(unsafe_code)]
    pub(super) fn copy(original: &Path, temporary: &Path) -> Result<(), SaveError> {
        let (from, to) = (cstring(original)?, cstring(temporary)?);
        let meta = fs::metadata(original)?;
        if meta.st_flags() & LOCKED_FLAGS != 0 {
            return Err(SaveError::ReadOnly);
        }
        let created = meta
            .created()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok());
        // SAFETY: both paths are NUL-terminated and outlive the call; no state is used.
        let copied = unsafe {
            copyfile(
                from.as_ptr(),
                to.as_ptr(),
                std::ptr::null_mut(),
                COPYFILE_ACL | COPYFILE_XATTR | COPYFILE_STAT,
            )
        };
        if copied != 0 {
            return Err(SaveError::Refused(
                "an attribute of the file cannot be kept",
            ));
        }
        let Some(created) = created else {
            return Err(SaveError::Refused("the creation date cannot be read"));
        };
        let mut list = AttrList {
            bitmapcount: ATTR_BIT_MAP_COUNT,
            reserved: 0,
            commonattr: ATTR_CMN_CRTIME,
            volattr: 0,
            dirattr: 0,
            fileattr: 0,
            forkattr: 0,
        };
        let mut when = TimeSpec {
            sec: created.as_secs() as i64,
            nsec: i64::from(created.subsec_nanos()),
        };
        // SAFETY: `list` and `when` live through the call and `when` is the size given.
        let set = unsafe {
            setattrlist(
                to.as_ptr(),
                &mut list,
                (&mut when as *mut TimeSpec).cast(),
                std::mem::size_of::<TimeSpec>(),
                0,
            )
        };
        if set != 0 {
            return Err(SaveError::Refused("the creation date cannot be kept"));
        }
        Ok(())
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod platform {
    use std::path::Path;

    use super::SaveError;

    /// Other systems keep what `rename` and the permissions keep.
    pub(super) fn copy(_original: &Path, _temporary: &Path) -> Result<(), SaveError> {
        Ok(())
    }
}
