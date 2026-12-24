//! Which texture goes into each of the five slots of a material, and what stands in for a texture
//! that is not there. Both renderers (OpenGL in core, Direct3D in the Windows app) bind with this
//! rule, so a part looks the same before and after its textures arrive.

use super::{Material, Slot};

/// A one-texel texture for a slot that has no texture yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placeholder {
    /// Colour: the base colour alone. Also what a slot the material does not use is given.
    White,
    /// Relief: a normal map that leaves the normal as it is.
    Flat,
    /// Metal and shadows: rough, not metal, not occluded.
    Data,
    /// Glow: nothing glows.
    Black,
}

impl Placeholder {
    pub const ALL: [Placeholder; 4] = [
        Placeholder::White,
        Placeholder::Flat,
        Placeholder::Data,
        Placeholder::Black,
    ];

    /// The texel, RGBA8. Make the texture with a format that is not sRGB (white and black read the
    /// same either way, flat and data must not be decoded).
    pub const fn texel(self) -> [u8; 4] {
        match self {
            Placeholder::White => [255, 255, 255, 255],
            Placeholder::Flat => [128, 128, 255, 255],
            Placeholder::Data => [255, 255, 0, 255],
            Placeholder::Black => [0, 0, 0, 255],
        }
    }
}

/// What a slot of a material is bound to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotBinding {
    /// The decoded scene texture with this index.
    Texture(usize),
    Placeholder(Placeholder),
}

/// The placeholder of a slot whose texture is named but has not arrived (or failed).
pub const fn waiting(slot: Slot) -> Placeholder {
    match slot {
        Slot::Color => Placeholder::White,
        Slot::Relief => Placeholder::Flat,
        Slot::Metal | Slot::Shadow => Placeholder::Data,
        Slot::Glow => Placeholder::Black,
    }
}

/// The scene texture each slot of `material` names, `None` for a slot with no texture or one that
/// names a texture the scene (with `texture_count` of them) does not have. A renderer keeps this per
/// material and calls [`resolve`] when it draws.
pub fn named(material: &Material, texture_count: usize) -> [Option<usize>; 5] {
    Slot::ALL.map(|slot| {
        material
            .slot_texture(slot)
            .map(|t| t.texture as usize)
            .filter(|&t| t < texture_count)
    })
}

/// Where each of the five slots reads from. `ready(i)` says that scene texture `i` is on the GPU. A
/// slot with no texture gets white (the shader ignores a relief slot by its flag); one that names a
/// texture that is not ready gets [`waiting`].
pub fn resolve(named: [Option<usize>; 5], ready: impl Fn(usize) -> bool) -> [SlotBinding; 5] {
    let mut out = [SlotBinding::Placeholder(Placeholder::White); 5];
    for (k, slot) in Slot::ALL.into_iter().enumerate() {
        out[k] = match named[k] {
            None => SlotBinding::Placeholder(Placeholder::White),
            Some(t) if ready(t) => SlotBinding::Texture(t),
            Some(_) => SlotBinding::Placeholder(waiting(slot)),
        };
    }
    out
}

/// [`resolve`] of [`named`], for a material whose textures are all in range.
pub fn bindings(material: &Material, ready: impl Fn(usize) -> bool) -> [SlotBinding; 5] {
    resolve(named(material, usize::MAX), ready)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model3d::{Relief, Shadow, TextureRef};

    fn reference(texture: u32) -> TextureRef {
        TextureRef {
            texture,
            transform: None,
        }
    }

    #[test]
    fn a_missing_texture_is_white_and_a_pending_one_is_neutral_for_its_slot() {
        let m = Material {
            base_color_texture: Some(reference(0)),
            relief: Some(Relief {
                texture: reference(1),
                scale: 1.0,
            }),
            metal_texture: Some(reference(2)),
            glow_texture: Some(reference(3)),
            shadow: Some(Shadow {
                texture: reference(2),
                strength: 1.0,
            }),
            ..Material::default()
        };
        let none = bindings(&Material::default(), |_| true);
        assert!(
            none.iter()
                .all(|b| *b == SlotBinding::Placeholder(Placeholder::White))
        );
        let waiting_for_all = |b: SlotBinding| match b {
            SlotBinding::Placeholder(p) => p,
            SlotBinding::Texture(_) => panic!("a texture that is not ready"),
        };
        assert_eq!(
            bindings(&m, |_| false).map(waiting_for_all),
            [
                Placeholder::White,
                Placeholder::Flat,
                Placeholder::Data,
                Placeholder::Black,
                Placeholder::Data
            ]
        );
        // The image that metal and shadows share is one texture, ready for both at once.
        let ready = bindings(&m, |i| i == 2);
        assert_eq!(ready[2], SlotBinding::Texture(2));
        assert_eq!(ready[4], SlotBinding::Texture(2));
        assert_eq!(ready[0], SlotBinding::Placeholder(Placeholder::White));
    }

    #[test]
    fn a_texture_the_scene_does_not_have_is_no_texture() {
        let m = Material {
            glow_texture: Some(reference(7)),
            ..Material::default()
        };
        assert_eq!(named(&m, 3), [None; 5]);
        assert_eq!(named(&m, 8)[3], Some(7));
    }

    #[test]
    fn the_neutral_texels_change_nothing() {
        // Data: occlusion 1 (red), roughness 1 (green), metal 0 (blue).
        assert_eq!(Placeholder::Data.texel(), [255, 255, 0, 255]);
        // Flat: x and y near 0 after `2 c - 1`, z 1.
        let [x, y, z, _] = Placeholder::Flat.texel();
        assert!((f32::from(x) / 255.0 * 2.0 - 1.0).abs() < 0.01);
        assert!((f32::from(y) / 255.0 * 2.0 - 1.0).abs() < 0.01);
        assert_eq!(z, 255);
    }
}
