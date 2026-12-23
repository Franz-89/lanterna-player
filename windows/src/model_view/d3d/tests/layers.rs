//! The material layers on the Direct3D renderer: relief, metal, glow, baked shadows and colour
//! change the picture, and each can be switched off, with the same expectations as the OpenGL tests of
//! core (`core/tests/model3d_gl.rs`).

use super::*;
use lanterna_core::model3d::{
    ModelLayer, ModelLayers, Relief, Shadow, Texture, TextureRole, TextureSource,
};

/// A square facing the camera whose texture coordinates run 0..1 left to right and top to bottom,
/// with `textures` as the scene's textures (role and one texel each).
struct Quad {
    material: Material,
    textures: Vec<(TextureRole, [u8; 4])>,
    /// Which of the textures have arrived.
    arrived: Vec<bool>,
}

impl Quad {
    fn new(material: Material) -> Self {
        Self {
            material,
            textures: Vec::new(),
            arrived: Vec::new(),
        }
    }

    /// Adds a texture, arrived or not, and returns its index for the material to name.
    fn texture(&mut self, role: TextureRole, texel: [u8; 4], arrived: bool) -> u32 {
        self.textures.push((role, texel));
        self.arrived.push(arrived);
        (self.textures.len() - 1) as u32
    }

    /// The pixel at the middle of the square, lit from `light`, with `layers` on.
    fn draw(&self, r: &mut D3dRenderer, light: [f32; 3], layers: ModelLayers) -> [u8; 3] {
        let corner = |x: f32, y: f32, u: f32, v: f32| vertex(x, y, 0.5, [u, v]);
        let (bl, br, tr, tl) = (
            corner(-1.0, -1.0, 0.0, 1.0),
            corner(1.0, -1.0, 1.0, 1.0),
            corner(1.0, 1.0, 1.0, 0.0),
            corner(-1.0, 1.0, 0.0, 0.0),
        );
        let mut s = scene(
            vec![bl, br, tr, bl, tr, tl],
            vec![Part {
                first_index: 0,
                index_count: 6,
                material: Some(0),
            }],
            vec![self.material.clone()],
        );
        for (role, _) in &self.textures {
            s.textures.push(Texture {
                source: TextureSource::File("unused.png".into()),
                wrap_s: Wrap::Clamp,
                wrap_t: Wrap::Clamp,
                role: *role,
            });
        }
        r.set_scene(&s).expect("upload");
        for (i, ((_, texel), arrived)) in self.textures.iter().zip(&self.arrived).enumerate() {
            if *arrived {
                let one = DecodedTexture {
                    width: 1,
                    height: 1,
                    rgba: texel.to_vec(),
                };
                r.set_texture(i, &one).expect("texture");
            }
        }
        let frame = ModelFrame {
            light,
            layers,
            ..clip_frame()
        };
        draw_loaded(r, &frame, W, H).rgb(W / 2, H / 2)
    }

    fn lit(&self, r: &mut D3dRenderer, light: [f32; 3]) -> [u8; 3] {
        self.draw(r, light, ModelLayers::ALL)
    }
}

fn texture_ref(texture: u32) -> TextureRef {
    TextureRef {
        texture,
        transform: None,
    }
}

fn brightness(p: [u8; 3]) -> i32 {
    p.iter().map(|&c| i32::from(c)).sum()
}

const FROM_THE_RIGHT: [f32; 3] = [0.8, 0.0, 0.6];
const FROM_ABOVE: [f32; 3] = [0.0, 0.8, 0.6];

/// A material dark enough that the light does not saturate the picture.
fn dim() -> Material {
    Material {
        base_color: [0.25, 0.25, 0.25, 1.0],
        ..Material::default()
    }
}

fn relief_quad(texel: [u8; 4], arrived: bool) -> Quad {
    let mut quad = Quad::new(dim());
    let t = quad.texture(TextureRole::Normal, texel, arrived);
    quad.material.relief = Some(Relief {
        texture: texture_ref(t),
        scale: 1.0,
    });
    quad
}

#[test]
fn a_normal_map_leaning_along_u_or_up_the_image_lights_the_side_it_leans_to() {
    let mut r = renderer();
    let plain = Quad::new(dim());
    let flat_right = brightness(plain.lit(&mut r, FROM_THE_RIGHT));
    let flat_above = brightness(plain.lit(&mut r, FROM_ABOVE));
    // Red above 128 leans to +U: the right of the picture.
    let right = brightness(relief_quad([220, 128, 200, 255], true).lit(&mut r, FROM_THE_RIGHT));
    let left = brightness(relief_quad([36, 128, 200, 255], true).lit(&mut r, FROM_THE_RIGHT));
    assert!(right > flat_right + 20, "{right} against flat {flat_right}");
    assert!(left < flat_right - 20, "{left} against flat {flat_right}");
    // Green above 128 leans up the image (glTF green is up).
    let up = brightness(relief_quad([128, 220, 200, 255], true).lit(&mut r, FROM_ABOVE));
    let down = brightness(relief_quad([128, 36, 200, 255], true).lit(&mut r, FROM_ABOVE));
    assert!(up > flat_above + 20, "{up} against flat {flat_above}");
    assert!(down < flat_above - 20, "{down} against flat {flat_above}");
}

#[test]
fn relief_off_or_not_arrived_is_the_surface_without_relief() {
    let mut r = renderer();
    let none = Quad::new(dim()).lit(&mut r, FROM_THE_RIGHT);
    let leaning = relief_quad([220, 128, 200, 255], true);
    let off = ModelLayers::ALL.without(ModelLayer::Relief);
    assert_eq!(leaning.draw(&mut r, FROM_THE_RIGHT, off), none);
    assert_ne!(leaning.lit(&mut r, FROM_THE_RIGHT), none);
    // The flat placeholder is 128, a hair off the middle, and must not be read as sRGB.
    let waiting = relief_quad([220, 128, 200, 255], false).lit(&mut r, FROM_THE_RIGHT);
    assert!(near(waiting, none, 2), "{waiting:?} against {none:?}");
}

#[test]
fn the_metal_switch_gives_back_a_plain_rough_surface() {
    let mut r = renderer();
    let shiny = Material {
        base_color: [0.9, 0.5, 0.2, 1.0],
        metallic: 1.0,
        roughness: 0.2,
        ..Material::default()
    };
    let quad = Quad::new(shiny.clone());
    let off = ModelLayers::ALL.without(ModelLayer::Metal);
    let plain = Material {
        metallic: 0.0,
        roughness: 0.7,
        ..shiny
    };
    let expected = Quad::new(plain).lit(&mut r, FROM_THE_RIGHT);
    assert_eq!(quad.draw(&mut r, FROM_THE_RIGHT, off), expected);
    assert_ne!(quad.lit(&mut r, FROM_THE_RIGHT), expected);
}

#[test]
fn a_metal_texture_is_read_as_data_not_as_colour() {
    let mut r = renderer();
    let base = Material {
        base_color: [0.9, 0.5, 0.2, 1.0],
        ..Material::default()
    };
    let with = |texel: [u8; 4]| {
        let mut quad = Quad::new(base.clone());
        let t = quad.texture(TextureRole::Data, texel, true);
        quad.material.metal_texture = Some(texture_ref(t));
        quad
    };
    // Green is roughness, blue is metal: rough without metal against polished metal.
    let rough = with([255, 255, 0, 255]).lit(&mut r, FROM_THE_RIGHT);
    let metal = with([255, 40, 255, 255]).lit(&mut r, FROM_THE_RIGHT);
    assert_ne!(rough, metal);
    let off = ModelLayers::ALL.without(ModelLayer::Metal);
    assert_eq!(
        with([255, 40, 255, 255]).draw(&mut r, FROM_THE_RIGHT, off),
        with([255, 255, 0, 255]).draw(&mut r, FROM_THE_RIGHT, off)
    );
}

#[test]
fn glow_lights_the_surface_only_once_its_texture_is_there_and_the_layer_is_on() {
    let mut r = renderer();
    let dark = Material {
        base_color: [0.05, 0.05, 0.05, 1.0],
        emissive: [1.0, 1.0, 1.0],
        ..Material::default()
    };
    let glow = |arrived| {
        let mut quad = Quad::new(dark.clone());
        let t = quad.texture(TextureRole::Glow, [255, 0, 0, 255], arrived);
        quad.material.glow_texture = Some(texture_ref(t));
        quad
    };
    let unlit = Quad::new(Material {
        emissive: [0.0; 3],
        ..dark.clone()
    })
    .lit(&mut r, FROM_THE_RIGHT);
    let arrived = glow(true);
    let on = arrived.lit(&mut r, FROM_THE_RIGHT);
    assert!(
        on[0] > unlit[0] + 100 && on[1] <= unlit[1] + 2,
        "{on:?} {unlit:?}"
    );
    let off = ModelLayers::ALL.without(ModelLayer::Glow);
    assert_eq!(arrived.draw(&mut r, FROM_THE_RIGHT, off), unlit);
    // Not arrived: black, so the surface is not lit by the factor alone.
    assert_eq!(glow(false).lit(&mut r, FROM_THE_RIGHT), unlit);
}

#[test]
fn the_shadow_switch_removes_the_baked_darkness() {
    let mut r = renderer();
    let baked = |arrived| {
        let mut quad = Quad::new(Material::default());
        // Occlusion is the red channel: 0 is fully shut in.
        let t = quad.texture(TextureRole::Data, [0, 255, 0, 255], arrived);
        quad.material.shadow = Some(Shadow {
            texture: texture_ref(t),
            strength: 1.0,
        });
        quad
    };
    let none = Quad::new(Material::default()).lit(&mut r, FROM_THE_RIGHT);
    let on = baked(true).lit(&mut r, FROM_THE_RIGHT);
    assert!(
        brightness(on) < brightness(none) - 10,
        "{on:?} against {none:?}"
    );
    let off = ModelLayers::ALL.without(ModelLayer::Shadows);
    assert_eq!(baked(true).draw(&mut r, FROM_THE_RIGHT, off), none);
    assert_eq!(
        baked(false).lit(&mut r, FROM_THE_RIGHT),
        none,
        "open until it arrives"
    );
}

#[test]
fn colour_off_is_grey_clay_that_keeps_the_alpha_mask() {
    let mut r = renderer();
    let masked = |alpha| {
        let mut quad = Quad::new(Material {
            alpha: AlphaMode::Mask(0.5),
            ..Material::default()
        });
        let t = quad.texture(TextureRole::Color, [230, 40, 40, alpha], true);
        quad.material.base_color_texture = Some(texture_ref(t));
        quad
    };
    let off = ModelLayers::ALL.without(ModelLayer::Color);
    let coloured = masked(255).lit(&mut r, FROM_THE_RIGHT);
    assert!(coloured[0] > coloured[1] + 40, "{coloured:?}");
    let clay = masked(255).draw(&mut r, FROM_THE_RIGHT, off);
    assert!(
        (i32::from(clay[0]) - i32::from(clay[1])).abs() <= 2
            && (i32::from(clay[1]) - i32::from(clay[2])).abs() <= 2,
        "grey, got {clay:?}"
    );
    assert!(brightness(clay) > 150, "{clay:?}");
    // A texel under the cutoff is still cut away with the colour off.
    let hole = masked(10).draw(&mut r, FROM_THE_RIGHT, off);
    assert!(near(hole, background(), 2), "{hole:?}");
}
