//! The points of a cloud on the GPU: one instance buffer of [`Point`]s, drawn as camera-facing quads
//! (a strip of 4 vertices per instance) by the `point_vs` and `point_fs` entry points of the shader.
//! The program is built the first time a scene with points is loaded, so a model of triangles pays
//! nothing for it.

use glow::HasContext;

use super::{bytes_of, check_memory, compile_program, glsl_layout, shader};
use crate::model3d::shader::CloudUniforms;
use crate::model3d::{CloudInfo, ModelFrame, Point};

/// The cloud block sits on this uniform buffer binding point (the WGSL group).
const CLOUD_POINT: u32 = 2;
const POINT_BYTES: usize = size_of::<Point>();

/// The program of the points and the buffer of its block.
pub(super) struct PointProgram {
    program: glow::Program,
    block: glow::Buffer,
}

impl PointProgram {
    /// # Safety
    /// The context must be current.
    pub unsafe fn create(gl: &glow::Context, es: bool) -> Result<Self, String> {
        let (vertex, fragment, attributes, blocks) = if es {
            (
                shader::POINTS_GLSL_ES300_VERTEX,
                shader::POINTS_GLSL_ES300_FRAGMENT,
                glsl_layout::POINTS_ES300_ATTRIBUTES,
                glsl_layout::POINTS_ES300_BLOCKS,
            )
        } else {
            (
                shader::POINTS_GLSL150_VERTEX,
                shader::POINTS_GLSL150_FRAGMENT,
                glsl_layout::POINTS150_ATTRIBUTES,
                glsl_layout::POINTS150_BLOCKS,
            )
        };
        // One instance per point needs a divisor on the attributes: GL 3.3, ES 3.0, or the
        // extension on a 3.2 context.
        let version = gl.version();
        if !version.is_embedded
            && (version.major, version.minor) < (3, 3)
            && !gl
                .supported_extensions()
                .contains("GL_ARB_instanced_arrays")
        {
            return Err("point clouds need OpenGL 3.3 (or ARB_instanced_arrays)".into());
        }
        // SAFETY: the context is current (caller); the objects are created and owned here.
        unsafe {
            let program = compile_program(gl, vertex, fragment, attributes, blocks)?;
            let made = gl.create_buffer().inspect(|&block| {
                gl.bind_buffer(glow::UNIFORM_BUFFER, Some(block));
                gl.buffer_data_size(
                    glow::UNIFORM_BUFFER,
                    CloudUniforms::SIZE as i32,
                    glow::DYNAMIC_DRAW,
                );
            });
            match made {
                Ok(block) => Ok(Self { program, block }),
                Err(e) => {
                    gl.delete_program(program);
                    Err(e)
                }
            }
        }
    }

    /// # Safety
    /// The context must be current.
    pub unsafe fn delete(&self, gl: &glow::Context) {
        // SAFETY: the objects are ours (caller keeps the context current).
        unsafe {
            gl.delete_program(self.program);
            gl.delete_buffer(self.block);
        }
    }
}

/// The points of the scene that is loaded.
pub(super) struct Cloud {
    pub vao: glow::VertexArray,
    pub buffer: glow::Buffer,
    pub info: CloudInfo,
    pub total: usize,
}

/// Bytes of the cloud sent to the GPU at a time.
const UPLOAD_PIECE: usize = 8 << 20;

impl Cloud {
    /// Uploads the points (static draw). `created` takes the buffer, so the caller can delete it
    /// when a later step fails.
    ///
    /// # Safety
    /// The context must be current.
    pub unsafe fn upload(
        gl: &glow::Context,
        points: &[Point],
        info: CloudInfo,
        created: &mut Vec<glow::Buffer>,
    ) -> Result<Self, String> {
        let bytes = points.len() * POINT_BYTES;
        if bytes > i32::MAX as usize {
            return Err(format!(
                "the cloud is too big for the GPU ({} points)",
                points.len()
            ));
        }
        // SAFETY: the context is current (caller); the objects are ours.
        unsafe {
            let buffer = gl.create_buffer()?;
            created.push(buffer);
            let vao = gl.create_vertex_array()?;
            gl.bind_vertex_array(Some(vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffer));
            // Allocate, then fill in pieces: the driver commits its memory as it goes instead of
            // copying the whole cloud through one staging block.
            gl.buffer_data_size(glow::ARRAY_BUFFER, bytes as i32, glow::STATIC_DRAW);
            let all = bytes_of(points, bytes);
            for (k, piece) in all.chunks(UPLOAD_PIECE).enumerate() {
                gl.buffer_sub_data_u8_slice(glow::ARRAY_BUFFER, (k * UPLOAD_PIECE) as i32, piece);
            }
            let stride = POINT_BYTES as i32;
            gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, stride, 0);
            gl.vertex_attrib_pointer_f32(1, 4, glow::UNSIGNED_BYTE, true, stride, 12);
            gl.vertex_attrib_pointer_f32(2, 4, glow::BYTE, true, stride, 16);
            for location in 0..3 {
                gl.enable_vertex_attrib_array(location);
                gl.vertex_attrib_divisor(location, 1);
            }
            if let Err(e) = check_memory(gl, "the cloud") {
                gl.delete_vertex_array(vao);
                return Err(e);
            }
            Ok(Self {
                vao,
                buffer,
                info,
                total: points.len(),
            })
        }
    }

    /// Draws the points the frame asks for into the bound framebuffer of `size` pixels.
    ///
    /// # Safety
    /// The context must be current, the frame block bound at the frame point.
    pub unsafe fn draw(
        &self,
        gl: &glow::Context,
        program: &PointProgram,
        frame: &ModelFrame,
        size: (i32, i32),
    ) {
        let (uniforms, count) = CloudUniforms::new(
            frame,
            &self.info,
            self.total,
            (size.0.max(1) as u32, size.1.max(1) as u32),
        );
        // SAFETY: the context is current (caller); the objects are ours.
        unsafe {
            gl.use_program(Some(program.program));
            gl.bind_buffer(glow::UNIFORM_BUFFER, Some(program.block));
            gl.buffer_sub_data_u8_slice(glow::UNIFORM_BUFFER, 0, uniforms.as_bytes());
            gl.bind_buffer_base(glow::UNIFORM_BUFFER, CLOUD_POINT, Some(program.block));
            gl.bind_vertex_array(Some(self.vao));
            gl.draw_arrays_instanced(glow::TRIANGLE_STRIP, 0, 4, count as i32);
        }
    }

    /// # Safety
    /// The context must be current.
    pub unsafe fn delete(&self, gl: &glow::Context) {
        // SAFETY: the objects are ours.
        unsafe {
            gl.delete_vertex_array(self.vao);
            gl.delete_buffer(self.buffer);
        }
    }
}
