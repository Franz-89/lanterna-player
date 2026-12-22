//! The screenshot command.

use super::*;

impl Inner {
    /// Saves the current frame to Pictures/Lanterna; the OSD tells how it went when the player answers.
    pub(super) fn screenshot(self: &Rc<Self>) {
        let Some(dir) = screenshots_dir() else {
            self.osd_error(|| i18n::screenshot_failed().to_owned());
            return;
        };
        let title = self.s.borrow().media_path.as_ref().map(|p| {
            let name = lanterna_core::media::address::display_name(p);
            std::path::Path::new(&name)
                .file_stem()
                .map_or(name.clone(), |s| s.to_string_lossy().into_owned())
        });
        let stamp = glib::DateTime::now_local()
            .ok()
            .and_then(|t| t.format("%Y-%m-%d %H-%M-%S").ok())
            .map(|s| s.to_string())
            .unwrap_or_else(|| "now".to_string());
        // Two shots in one second get two names; the core keeps the name apart from the other.
        let path = screenshot_path(
            &dir,
            title.as_deref().unwrap_or_default(),
            i18n::app_name(),
            &stamp,
        );
        self.controller.screenshot(path);
    }
}
/// Pictures/Lanterna in the user's pictures folder (the XDG one, else `~/Pictures`).
fn screenshots_dir() -> Option<PathBuf> {
    let pictures = glib::user_special_dir(glib::UserDirectory::Pictures).or_else(|| {
        glib::home_dir()
            .exists()
            .then(|| glib::home_dir().join("Pictures"))
    })?;
    Some(pictures.join(i18n::app_name()))
}
