//! The preview of an edited picture: the numbers of the pass the layer draws mpv's picture with, and its shader.

use std::sync::{Arc, Mutex};

use lanterna_core as lc;
use lc::image::edit::{CURVE_TABLE_SIZE, edit_pass_glsl};

use crate::player::Player;
use crate::sync::lock_unpoisoned;

/// The fragment shader of the pass, for the core profile of the layer's context (GLSL 150). A triangle over the whole
/// surface is drawn with it.
#[uniffi::export]
pub fn edit_pass_shader() -> String {
    edit_pass_glsl(false)
}

/// A float uniform of the shader.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct EditUniform {
    pub name: String,
    pub value: f32,
}

/// The curves as a texture of `width` x 1 pixels: red, green, blue and alpha, 16 bits each in the byte order of the
/// machine.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EditCurves {
    pub width: u32,
    pub pixels: Vec<u8>,
}

/// What the pass needs for one frame.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct EditPass {
    /// The size of the picture mpv draws, not flipped, into a texture of the app.
    pub width: u32,
    pub height: u32,
    pub uniforms: Vec<EditUniform>,
    /// The curves when they are not the ones given last.
    pub curves: Option<EditCurves>,
}

/// Gives the pass of each frame. New textures need a new one: it remembers which curves it gave.
#[derive(Default, uniffi::Object)]
pub struct EditPassSource {
    /// Kept, so that the table of another session is never taken for this one.
    given: Mutex<Option<Arc<Vec<u16>>>>,
}

impl EditPassSource {
    pub(super) fn curves(&self, table: Arc<Vec<u16>>) -> Option<EditCurves> {
        let mut given = lock_unpoisoned(&self.given);
        if given.as_ref().is_some_and(|old| Arc::ptr_eq(old, &table)) {
            return None;
        }
        let pixels = table.iter().flat_map(|v| v.to_ne_bytes()).collect();
        *given = Some(table);
        Some(EditCurves {
            width: CURVE_TABLE_SIZE as u32,
            pixels,
        })
    }
}

#[uniffi::export]
impl EditPassSource {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::default()
    }

    /// The pass for a surface of `width` x `height` pixels; `None` while no picture is edited.
    pub fn pass(&self, player: Arc<Player>, width: u32, height: u32) -> Option<EditPass> {
        let pass = player.inner.edit_pass(width, height)?;
        Some(EditPass {
            width: pass.picture.0,
            height: pass.picture.1,
            uniforms: pass
                .uniforms
                .iter()
                .map(|(name, value)| EditUniform {
                    name: (*name).to_owned(),
                    value: *value,
                })
                .collect(),
            curves: self.curves(pass.curves),
        })
    }
}
