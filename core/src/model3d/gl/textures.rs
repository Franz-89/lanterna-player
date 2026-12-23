//! The textures of the OpenGL renderer: the placeholders that stand in for a slot, and the upload of
//! a decoded texture in the format its role asks for.

use glow::HasContext;

use super::{check_memory, drain_errors};
use crate::model3d::{DecodedTexture, Placeholder, TextureRole, Wrap};

/// `GL_TEXTURE_MAX_ANISOTROPY_EXT` and `GL_MAX_TEXTURE_MAX_ANISOTROPY_EXT`.
pub(super) const TEXTURE_MAX_ANISOTROPY: u32 = 0x84FE;
pub(super) const MAX_TEXTURE_MAX_ANISOTROPY: u32 = 0x84FF;
/// Anisotropic filtering asked for when the GPU has it.
pub(super) const ANISOTROPY: f32 = 8.0;

fn wrap_mode(w: Wrap) -> i32 {
    (match w {
        Wrap::Repeat => glow::REPEAT,
        Wrap::Clamp => glow::CLAMP_TO_EDGE,
        Wrap::Mirror => glow::MIRRORED_REPEAT,
    }) as i32
}

/// The one-texel textures of [`Placeholder`], in the order of `Placeholder::ALL`.
pub(super) struct Placeholders([glow::Texture; 4]);

impl Placeholders {
    /// Makes the four textures; `made` collects them so a later failure can delete them.
    ///
    /// # Safety
    /// The context must be current.
    pub unsafe fn create(
        gl: &glow::Context,
        made: &mut Vec<glow::Texture>,
    ) -> Result<Self, String> {
        let mut out = Vec::with_capacity(4);
        for p in Placeholder::ALL {
            // SAFETY: the context is current (caller); the texture is created and owned here.
            let t = unsafe {
                let t = gl.create_texture()?;
                made.push(t);
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(t));
                gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
                gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, None);
                // Not sRGB: the flat normal and the data texels must reach the shader as they are.
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA8 as i32,
                    1,
                    1,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(Some(&p.texel())),
                );
                for parameter in [glow::TEXTURE_MIN_FILTER, glow::TEXTURE_MAG_FILTER] {
                    gl.tex_parameter_i32(glow::TEXTURE_2D, parameter, glow::NEAREST as i32);
                }
                t
            };
            out.push(t);
        }
        let textures: [glow::Texture; 4] = out
            .try_into()
            .map_err(|_| "the placeholder textures".to_string())?;
        Ok(Self(textures))
    }

    pub fn get(&self, placeholder: Placeholder) -> glow::Texture {
        let at = Placeholder::ALL
            .iter()
            .position(|&p| p == placeholder)
            .unwrap_or(0);
        self.0[at]
    }

    /// # Safety
    /// The context must be current.
    pub unsafe fn delete(&self, gl: &glow::Context) {
        for t in self.0 {
            // SAFETY: the textures are ours (caller promises the context).
            unsafe { gl.delete_texture(t) };
        }
    }
}

/// Uploads a decoded texture with mipmaps and anisotropic filtering when the GPU has it. Colour and
/// glow textures are `SRGB8_ALPHA8`, the others `RGBA8`. The pixels must match the size (checked by
/// the caller). Leaves unit 0 bound to the new texture; the caller restores the state.
///
/// # Safety
/// The context must be current.
pub(super) unsafe fn upload(
    gl: &glow::Context,
    texture: &DecodedTexture,
    role: TextureRole,
    wrap: (Wrap, Wrap),
    anisotropy: Option<f32>,
) -> Result<glow::Texture, String> {
    // SAFETY: the context is current (caller); the texture is created and owned here.
    unsafe {
        drain_errors(gl);
        let t = gl.create_texture()?;
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, Some(t));
        gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, None);
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
        gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
        gl.pixel_store_i32(glow::UNPACK_SKIP_PIXELS, 0);
        gl.pixel_store_i32(glow::UNPACK_SKIP_ROWS, 0);
        let format = if role.is_srgb() {
            glow::SRGB8_ALPHA8
        } else {
            glow::RGBA8
        };
        // Rows are top to bottom, the origin of the uv of the scene: no flip.
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            format as i32,
            texture.width as i32,
            texture.height as i32,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(Some(&texture.rgba)),
        );
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, wrap_mode(wrap.0));
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, wrap_mode(wrap.1));
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_MAG_FILTER,
            glow::LINEAR as i32,
        );
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_MIN_FILTER,
            glow::LINEAR_MIPMAP_LINEAR as i32,
        );
        if let Some(a) = anisotropy {
            gl.tex_parameter_f32(glow::TEXTURE_2D, TEXTURE_MAX_ANISOTROPY, a);
        }
        gl.generate_mipmap(glow::TEXTURE_2D);
        if let Err(e) = check_memory(gl, "a texture") {
            gl.delete_texture(t);
            return Err(e);
        }
        Ok(t)
    }
}
