//! Document portal paths turned back into real paths. Inside the Flatpak sandbox the file chooser,
//! drag and drop and "Open with" hand the app a file exported through the document portal
//! (`/run/flatpak/doc/<id>/<name>`): a folder holding only that file, so the folder playlist and the
//! subtitle files next to the video cannot be found. The portal tells where the file really is
//! (`GetHostPaths`); when the app can read it there (the Flatpak has read access to the host), that
//! path is used instead. Outside a sandbox, or when anything fails, the path stays as it was.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use gtk::prelude::*;
use gtk::{gio, glib};

/// Longest wait for the portal's answer: it is a local call, normally a few milliseconds.
const TIMEOUT: Duration = Duration::from_secs(1);

/// The real path of `path` when it is a document portal path the app can read there, else `path`.
/// Only such paths reach the session bus: they exist only where a document portal serves a sandbox
/// (`/run/flatpak/doc` inside the Flatpak, `/run/user/<uid>/doc` on the host), so a native run with
/// ordinary paths never opens a bus connection here. The call is synchronous, on the main thread,
/// with a short timeout.
pub fn host_path(path: PathBuf) -> PathBuf {
    let runtime_dir = glib::user_runtime_dir();
    let Some((id, rest)) = document_id(&path, &runtime_dir) else {
        return path;
    };
    match lookup(&id) {
        Some(host) => resolve(&host, &rest).filter(|p| p.exists()).unwrap_or(path),
        None => path,
    }
}

/// The document id and the path inside the document of a path under the document portal's mount:
/// `/run/flatpak/doc` in the sandbox, `/run/user/<uid>/doc` or `$XDG_RUNTIME_DIR/doc` outside it,
/// optionally through `by-app/<app id>/`. Any other path gives `None`.
fn document_id(path: &Path, runtime_dir: &Path) -> Option<(String, PathBuf)> {
    let inside = path
        .strip_prefix("/run/flatpak/doc")
        .or_else(|_| path.strip_prefix(runtime_dir.join("doc")))
        .ok()
        .or_else(|| {
            let user = path.strip_prefix("/run/user").ok()?;
            let mut c = user.components();
            let uid = c.next()?.as_os_str().to_str()?;
            let doc = c.next()?.as_os_str();
            (!uid.is_empty() && uid.bytes().all(|b| b.is_ascii_digit()) && doc == "doc")
                .then_some(c.as_path())
        })?;
    let mut parts = inside.components().map(|c| match c {
        Component::Normal(s) => Some(s),
        _ => None,
    });
    let mut id = parts.next()??;
    if id == "by-app" {
        parts.next()??;
        id = parts.next()??;
    }
    let rest: Option<PathBuf> = parts.collect();
    let rest = rest?;
    (rest.components().next().is_some()).then(|| (id.to_string_lossy().into_owned(), rest))
}

/// Where a path inside a document is on the host. The portal gives the exported file (or folder)
/// itself, and the first part of `rest` is its name.
fn resolve(host: &Path, rest: &Path) -> Option<PathBuf> {
    Some(host.parent()?.join(rest))
}

/// Asks the document portal for the host path of the document `id`.
fn lookup(id: &str) -> Option<PathBuf> {
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).ok()?;
    let reply = bus
        .call_sync(
            Some("org.freedesktop.portal.Documents"),
            "/org/freedesktop/portal/documents",
            "org.freedesktop.portal.Documents",
            "GetHostPaths",
            Some(&(vec![id],).to_variant()),
            Some(glib::VariantTy::new("(a{say})").ok()?),
            gio::DBusCallFlags::NONE,
            TIMEOUT.as_millis() as i32,
            gio::Cancellable::NONE,
        )
        .ok()?;
    let map = reply.child_value(0);
    for i in 0..map.n_children() {
        let entry = map.child_value(i);
        if entry.child_value(0).str() == Some(id) {
            return path_from_bytes(entry.child_value(1).fixed_array::<u8>().ok()?);
        }
    }
    None
}

/// A path from the portal's byte string (`ay`): usually NUL-terminated, not necessarily UTF-8.
fn path_from_bytes(bytes: &[u8]) -> Option<PathBuf> {
    let bytes = bytes.strip_suffix(&[0]).unwrap_or(bytes);
    (!bytes.is_empty()).then(|| PathBuf::from(OsStr::from_bytes(bytes)))
}

#[cfg(test)]
mod tests;
