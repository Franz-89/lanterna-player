//! mpv's two lists about user shaders, `glsl-shaders` and `glsl-shader-opts`. They are global and more
//! than one part of the player has entries in them (the log hook, the 360 shader, the photo editor), so
//! every change goes through here: read, only the caller's own entries changed, written back, under
//! [`Shared::shader_list`].

use super::*;

/// Two values of `sigmoid-slope` nobody can tell apart (the first is mpv's default); see
/// [`Shared::redraw_still`].
const REDRAW_SLOPES: [&str; 2] = ["6.5", "6.500001"];

/// `list` (the value of `glsl-shader-opts`) with the options that start with `prefix` replaced by
/// `own`, which come last.
fn with_own(list: &str, prefix: &str, own: &str) -> String {
    let mut merged: Vec<&str> = list
        .split(',')
        .filter(|entry| !entry.is_empty() && !entry.starts_with(prefix))
        .collect();
    if !own.is_empty() {
        merged.push(own);
    }
    merged.join(",")
}

impl Shared {
    /// Changes mpv's `glsl-shaders` as one list. It is set as an array, so a path keeps every
    /// character it has.
    pub(super) fn edit_shader_list(&self, edit: impl FnOnce(&mut Vec<String>)) -> Result<()> {
        let _guard = lock(&self.shader_list);
        let mut list = self.mpv.get_property_string_list("glsl-shaders")?;
        edit(&mut list);
        self.mpv.set_property_string_list("glsl-shaders", &list)
    }

    /// Replaces the shader options whose names start with `prefix` by `own` (`name=value,...`;
    /// empty takes them out) and leaves the others.
    pub(super) fn set_shader_options(&self, prefix: &str, own: &str) -> Result<()> {
        let _guard = lock(&self.shader_list);
        let list = self.mpv.get_property_string("glsl-shader-opts")?;
        self.mpv
            .set_property_string("glsl-shader-opts", &with_own(&list, prefix, own))
    }

    /// Makes mpv draw a still picture again.
    ///
    /// While a still picture is shown mpv keeps the frame it has drawn and does not see that a
    /// shader parameter changed. A renderer option that changes with it makes mpv draw the frame
    /// again. `sigmoid-slope` shapes only the upscaling, and moves by a millionth.
    pub(super) fn redraw_still(&self) {
        let slope = {
            let mut v = lock(&self.v360);
            v.redraw_slope = 1 - v.redraw_slope;
            REDRAW_SLOPES[v.redraw_slope]
        };
        if let Err(e) = self.mpv.set_property_string("sigmoid-slope", slope) {
            log::warn!("cannot draw the picture again: {e}");
        }
    }

    /// Puts `sigmoid-slope` back to `before`, drawing the picture again in any case.
    pub(super) fn redraw_still_with(&self, before: &str) {
        self.redraw_still();
        lock(&self.v360).redraw_slope = 0;
        if let Err(e) = self.mpv.set_property_string("sigmoid-slope", before) {
            log::warn!("cannot put sigmoid-slope back: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::with_own;

    #[test]
    fn each_owner_replaces_only_its_own_options() {
        assert_eq!(with_own("", "eq_", "eq_fov=90"), "eq_fov=90");
        assert_eq!(
            with_own("eq_fov=90,edit_on=1,eq_yaw=0", "eq_", "eq_fov=60,eq_yaw=5"),
            "edit_on=1,eq_fov=60,eq_yaw=5"
        );
        assert_eq!(
            with_own("other/x=1,edit_on=1", "edit_", ""),
            "other/x=1",
            "an option of the user's own shader stays"
        );
    }
}
