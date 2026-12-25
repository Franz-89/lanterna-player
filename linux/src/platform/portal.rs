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

/// The real path of each of `paths` that is a document portal path the app can read there, else
/// the path as it was. Only such paths reach the session bus: they exist only where a document
/// portal serves a sandbox (`/run/flatpak/doc` inside the Flatpak, `/run/user/<uid>/doc` on the
/// host), so a native run with ordinary paths never opens a bus connection here. All the
/// documents are asked in one call, which blocks the thread that makes it (the main thread, or a worker for what the
/// file conversion is given) for a short timeout at most.
pub fn host_paths(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let runtime_dir = glib::user_runtime_dir();
    let documents: Vec<Option<(String, PathBuf)>> = paths
        .iter()
        .map(|path| document_id(path, &runtime_dir))
        .collect();
    let mut ids: Vec<String> = documents
        .iter()
        .flatten()
        .map(|(id, _)| id.clone())
        .collect();
    ids.sort();
    ids.dedup();
    if ids.is_empty() {
        return paths;
    }
    let hosts = lookup(&ids);
    paths
        .into_iter()
        .zip(documents)
        .map(|(path, document)| {
            let Some((id, rest)) = document else {
                return path;
            };
            hosts
                .iter()
                .find(|(known, _)| *known == id)
                .and_then(|(_, host)| resolve(host, &rest))
                .filter(|p| p.exists())
                .unwrap_or(path)
        })
        .collect()
}

/// Whether `path` is one the document portal lends, when [`host_paths`] could not turn it back.
/// The folder of a lent file is a view of that one file: another file written there stays private
/// to the portal and never reaches the host.
pub fn is_document(path: &Path) -> bool {
    document_id(path, &glib::user_runtime_dir()).is_some()
}

/// Whether `dir` is the folder the portal makes to lend one file: nothing else written there
/// reaches the host. A lent folder, whose files are inside it under its name, is not one.
pub fn is_lent_file_folder(dir: &Path) -> bool {
    holds_one_file(dir, &glib::user_runtime_dir())
}

fn holds_one_file(dir: &Path, runtime_dir: &Path) -> bool {
    document_id(dir, runtime_dir).is_none() && document_id(&dir.join("file"), runtime_dir).is_some()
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

/// Asks the document portal for the host paths of the documents `ids`; one that it does not
/// know is left out. An unreachable portal gives nothing.
fn lookup(ids: &[String]) -> Vec<(String, PathBuf)> {
    let ask = || -> Option<glib::Variant> {
        let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).ok()?;
        bus.call_sync(
            Some("org.freedesktop.portal.Documents"),
            "/org/freedesktop/portal/documents",
            "org.freedesktop.portal.Documents",
            "GetHostPaths",
            Some(&(ids.to_vec(),).to_variant()),
            Some(glib::VariantTy::new("(a{say})").ok()?),
            gio::DBusCallFlags::NONE,
            TIMEOUT.as_millis() as i32,
            gio::Cancellable::NONE,
        )
        .ok()
    };
    let Some(reply) = ask() else {
        return Vec::new();
    };
    let map = reply.child_value(0);
    (0..map.n_children())
        .filter_map(|i| {
            let entry = map.child_value(i);
            let id = entry.child_value(0).str()?.to_owned();
            let path = path_from_bytes(entry.child_value(1).fixed_array::<u8>().ok()?)?;
            Some((id, path))
        })
        .collect()
}

/// A path from the portal's byte string (`ay`): usually NUL-terminated, not necessarily UTF-8.
fn path_from_bytes(bytes: &[u8]) -> Option<PathBuf> {
    let bytes = bytes.strip_suffix(&[0]).unwrap_or(bytes);
    (!bytes.is_empty()).then(|| PathBuf::from(OsStr::from_bytes(bytes)))
}

#[cfg(test)]
mod tests;
