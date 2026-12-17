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
/// `/run/flatpak/doc` in the sandbox, `$XDG_RUNTIME_DIR/doc` outside it, optionally through
/// `by-app/<app id>/`.
fn document_id(path: &Path, runtime_dir: &Path) -> Option<(String, PathBuf)> {
    let inside = path
        .strip_prefix("/run/flatpak/doc")
        .or_else(|_| path.strip_prefix(runtime_dir.join("doc")))
        .ok()?;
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
            let bytes = entry.child_value(1).fixed_array::<u8>().ok()?.to_vec();
            let bytes = bytes.strip_suffix(&[0]).unwrap_or(&bytes);
            return (!bytes.is_empty()).then(|| PathBuf::from(OsStr::from_bytes(bytes)));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUNTIME: &str = "/run/user/1000";

    #[test]
    fn sandbox_and_host_mounts_give_the_document_id() {
        let (id, rest) = document_id(
            Path::new("/run/flatpak/doc/Ab12/clip.mkv"),
            Path::new(RUNTIME),
        )
        .unwrap();
        assert_eq!(
            (id.as_str(), rest.as_path()),
            ("Ab12", Path::new("clip.mkv"))
        );
        let (id, rest) = document_id(
            Path::new("/run/user/1000/doc/Cd34/clip.mkv"),
            Path::new(RUNTIME),
        )
        .unwrap();
        assert_eq!(
            (id.as_str(), rest.as_path()),
            ("Cd34", Path::new("clip.mkv"))
        );
        let (id, rest) = document_id(
            Path::new("/run/user/1000/doc/by-app/io.github.franz_89.Lanterna/Ef56/folder/clip.mkv"),
            Path::new(RUNTIME),
        )
        .unwrap();
        assert_eq!(
            (id.as_str(), rest.as_path()),
            ("Ef56", Path::new("folder/clip.mkv"))
        );
    }

    #[test]
    fn other_paths_are_not_documents() {
        for p in [
            "/home/me/Videos/clip.mkv",
            "/run/flatpak/doc",
            "/run/flatpak/doc/Ab12",
            "/run/user/1000/doc/by-app/x",
        ] {
            assert!(
                document_id(Path::new(p), Path::new(RUNTIME)).is_none(),
                "{p}"
            );
        }
    }

    #[test]
    fn host_paths_join_what_follows_the_document() {
        let file = resolve(Path::new("/home/me/Videos/clip.mkv"), Path::new("clip.mkv"));
        assert_eq!(file.as_deref(), Some(Path::new("/home/me/Videos/clip.mkv")));
        let inside = resolve(
            Path::new("/media/disk/films"),
            Path::new("films/a/clip.mkv"),
        );
        assert_eq!(
            inside.as_deref(),
            Some(Path::new("/media/disk/films/a/clip.mkv"))
        );
    }

    #[test]
    fn a_path_that_is_not_a_document_comes_back_unchanged() {
        let p = PathBuf::from("/home/me/Videos/clip.mkv");
        assert_eq!(host_path(p.clone()), p);
    }
}
