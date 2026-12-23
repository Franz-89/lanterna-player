//! The GL state a draw touches. mpv's render context and GTK (or the macOS layer) share the
//! context with the renderer, so everything the renderer changes is read first and put back after.

use glow::HasContext;

/// Uniform buffer binding points the renderer uses: the frame block and the material block.
pub(super) const UBO_POINTS: usize = 2;
/// Texture units the model shader reads: one per material slot.
pub(super) const TEXTURE_UNITS: usize = 5;

/// Everything a draw or an upload may change, read from the context before and written back after.
///
/// What it covers: framebuffer, renderbuffer, program, vertex array, array buffer and uniform buffer
/// bindings (the generic one and points 0 and 1), the active texture unit and the 2D texture and the
/// sampler bound on each of the first [`TEXTURE_UNITS`] units, viewport, scissor, depth test and function and mask, blending and its functions, face
/// culling, stencil test, polygon offset, polygon mode (desktop), colour mask, clear colour and
/// depth, and the pixel unpack state. The element buffer is state of the vertex array and the
/// renderer only binds buffers while its own array is bound.
pub(super) struct SavedState {
    draw_fbo: Option<glow::Framebuffer>,
    read_fbo: Option<glow::Framebuffer>,
    renderbuffer: Option<glow::Renderbuffer>,
    program: Option<glow::Program>,
    vao: Option<glow::VertexArray>,
    array_buffer: Option<glow::Buffer>,
    uniform_buffer: Option<glow::Buffer>,
    ubo_points: [(u32, i64, i64); UBO_POINTS],
    active_texture: u32,
    textures: [Option<glow::Texture>; TEXTURE_UNITS],
    unpack_buffer: Option<glow::Buffer>,
    unpack: [i32; 4],
    viewport: [i32; 4],
    scissor: [i32; 4],
    scissor_test: bool,
    depth_test: bool,
    depth_func: i32,
    depth_mask: bool,
    blend: bool,
    blend_func: [i32; 4],
    cull_face: bool,
    stencil_test: bool,
    polygon_offset_fill: bool,
    polygon_offset: [f32; 2],
    color_mask: [bool; 4],
    clear_color: [f32; 4],
    clear_depth: f32,
    /// Front and back polygon mode (two values; desktop only).
    polygon_mode: Option<[i32; 2]>,
    blend_equation: [i32; 2],
    depth_range: [f32; 2],
    /// The sampler objects bound on the units (where sampler objects exist: GL 3.3, ES 3.0).
    sampler_objects: [Option<glow::Sampler>; TEXTURE_UNITS],
    samplers: bool,
    multisample: bool,
    /// `CLEAN_CAPS` in order, then `CLEAN_CAPS_DESKTOP` (read as off on ES).
    caps: [bool; CLEAN_CAPS.len() + CLEAN_CAPS_DESKTOP.len()],
}

/// Switches the draw needs off, whatever the host left on.
const CLEAN_CAPS: [u32; 3] = [
    glow::RASTERIZER_DISCARD,
    glow::SAMPLE_ALPHA_TO_COVERAGE,
    glow::SAMPLE_COVERAGE,
];
/// Desktop only: logic ops, primitive restart and the sRGB conversion of writes (the picture is
/// already encoded). `MULTISAMPLE` is the one the draw needs on.
const CLEAN_CAPS_DESKTOP: [u32; 3] = [
    glow::COLOR_LOGIC_OP,
    glow::PRIMITIVE_RESTART,
    glow::FRAMEBUFFER_SRGB,
];
const MULTISAMPLE: u32 = 0x809D;

const UNPACK_PARAMETERS: [u32; 4] = [
    glow::UNPACK_ALIGNMENT,
    glow::UNPACK_ROW_LENGTH,
    glow::UNPACK_SKIP_PIXELS,
    glow::UNPACK_SKIP_ROWS,
];

fn buffer_of(id: i32) -> Option<glow::Buffer> {
    u32::try_from(id)
        .ok()
        .and_then(std::num::NonZeroU32::new)
        .map(glow::NativeBuffer)
}

impl SavedState {
    /// Reads the state. `es` is true for an OpenGL ES context (no polygon mode).
    ///
    /// # Safety
    /// The context must be current.
    pub unsafe fn save(gl: &glow::Context, es: bool) -> Self {
        // SAFETY: every call below is a glGet* on the current context, as the caller promises.
        unsafe {
            let mut viewport = [0; 4];
            gl.get_parameter_i32_slice(glow::VIEWPORT, &mut viewport);
            let mut scissor = [0; 4];
            gl.get_parameter_i32_slice(glow::SCISSOR_BOX, &mut scissor);
            let mut blend_func = [0; 4];
            blend_func[0] = gl.get_parameter_i32(glow::BLEND_SRC_RGB);
            blend_func[1] = gl.get_parameter_i32(glow::BLEND_DST_RGB);
            blend_func[2] = gl.get_parameter_i32(glow::BLEND_SRC_ALPHA);
            blend_func[3] = gl.get_parameter_i32(glow::BLEND_DST_ALPHA);
            let mut clear_color = [0.0; 4];
            gl.get_parameter_f32_slice(glow::COLOR_CLEAR_VALUE, &mut clear_color);
            let mut depth_range = [0.0; 2];
            gl.get_parameter_f32_slice(glow::DEPTH_RANGE, &mut depth_range);
            let mut offset = [0.0; 2];
            offset[0] = gl.get_parameter_f32(glow::POLYGON_OFFSET_FACTOR);
            offset[1] = gl.get_parameter_f32(glow::POLYGON_OFFSET_UNITS);
            let ubo_points = std::array::from_fn(|i| {
                (
                    gl.get_parameter_indexed_i32(glow::UNIFORM_BUFFER_BINDING, i as u32) as u32,
                    gl.get_parameter_indexed_i64(glow::UNIFORM_BUFFER_START, i as u32),
                    gl.get_parameter_indexed_i64(glow::UNIFORM_BUFFER_SIZE, i as u32),
                )
            });
            let unpack = UNPACK_PARAMETERS.map(|p| gl.get_parameter_i32(p));
            // A unit's texture is read with that unit active, then the active unit is read back.
            let active_texture = gl.get_parameter_i32(glow::ACTIVE_TEXTURE) as u32;
            let samplers = es || (gl.version().major, gl.version().minor) >= (3, 3);
            let mut textures = [None; TEXTURE_UNITS];
            let mut sampler_objects = [None; TEXTURE_UNITS];
            for unit in 0..TEXTURE_UNITS {
                gl.active_texture(glow::TEXTURE0 + unit as u32);
                textures[unit] = gl.get_parameter_texture(glow::TEXTURE_BINDING_2D);
                if samplers {
                    sampler_objects[unit] = gl.get_parameter_sampler(glow::SAMPLER_BINDING);
                }
            }
            let mut caps = [false; CLEAN_CAPS.len() + CLEAN_CAPS_DESKTOP.len()];
            gl.active_texture(active_texture);
            for (i, cap) in CLEAN_CAPS.iter().enumerate() {
                caps[i] = gl.is_enabled(*cap);
            }
            if !es {
                for (i, cap) in CLEAN_CAPS_DESKTOP.iter().enumerate() {
                    caps[CLEAN_CAPS.len() + i] = gl.is_enabled(*cap);
                }
            }
            let polygon_mode = (!es).then(|| {
                let mut mode = [0; 2];
                gl.get_parameter_i32_slice(glow::POLYGON_MODE, &mut mode);
                mode
            });
            Self {
                blend_equation: [
                    gl.get_parameter_i32(glow::BLEND_EQUATION_RGB),
                    gl.get_parameter_i32(glow::BLEND_EQUATION_ALPHA),
                ],
                depth_range,
                sampler_objects,
                samplers,
                caps,
                multisample: !es && gl.is_enabled(MULTISAMPLE),
                draw_fbo: gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING),
                read_fbo: gl.get_parameter_framebuffer(glow::READ_FRAMEBUFFER_BINDING),
                renderbuffer: gl.get_parameter_renderbuffer(glow::RENDERBUFFER_BINDING),
                program: gl.get_parameter_program(glow::CURRENT_PROGRAM),
                vao: gl.get_parameter_vertex_array(glow::VERTEX_ARRAY_BINDING),
                array_buffer: gl.get_parameter_buffer(glow::ARRAY_BUFFER_BINDING),
                uniform_buffer: gl.get_parameter_buffer(glow::UNIFORM_BUFFER_BINDING),
                ubo_points,
                active_texture,
                textures,
                unpack_buffer: gl.get_parameter_buffer(glow::PIXEL_UNPACK_BUFFER_BINDING),
                unpack,
                viewport,
                scissor,
                scissor_test: gl.is_enabled(glow::SCISSOR_TEST),
                depth_test: gl.is_enabled(glow::DEPTH_TEST),
                depth_func: gl.get_parameter_i32(glow::DEPTH_FUNC),
                depth_mask: gl.get_parameter_bool(glow::DEPTH_WRITEMASK),
                blend: gl.is_enabled(glow::BLEND),
                blend_func,
                cull_face: gl.is_enabled(glow::CULL_FACE),
                stencil_test: gl.is_enabled(glow::STENCIL_TEST),
                polygon_offset_fill: gl.is_enabled(glow::POLYGON_OFFSET_FILL),
                polygon_offset: offset,
                color_mask: gl.get_parameter_bool_array::<4>(glow::COLOR_WRITEMASK),
                clear_color,
                clear_depth: gl.get_parameter_f32(glow::DEPTH_CLEAR_VALUE),
                polygon_mode,
            }
        }
    }

    /// Writes the state back.
    ///
    /// # Safety
    /// The context must be current, and the objects bound before must still exist.
    pub unsafe fn restore(&self, gl: &glow::Context) {
        let enable = |cap: u32, on: bool| {
            // SAFETY: plain state calls on the current context.
            unsafe {
                if on {
                    gl.enable(cap);
                } else {
                    gl.disable(cap);
                }
            }
        };
        // SAFETY: the caller promises a current context; the bound objects were alive when read.
        unsafe {
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, self.draw_fbo);
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, self.read_fbo);
            gl.bind_renderbuffer(glow::RENDERBUFFER, self.renderbuffer);
            gl.use_program(self.program);
            gl.bind_vertex_array(self.vao);
            gl.bind_buffer(glow::ARRAY_BUFFER, self.array_buffer);
            for (i, &(id, start, size)) in self.ubo_points.iter().enumerate() {
                let buffer = buffer_of(id as i32);
                match buffer {
                    Some(_) if size > 0 => gl.bind_buffer_range(
                        glow::UNIFORM_BUFFER,
                        i as u32,
                        buffer,
                        start as i32,
                        size as i32,
                    ),
                    _ => gl.bind_buffer_base(glow::UNIFORM_BUFFER, i as u32, buffer),
                }
            }
            gl.bind_buffer(glow::UNIFORM_BUFFER, self.uniform_buffer);
            for (unit, texture) in self.textures.iter().enumerate() {
                gl.active_texture(glow::TEXTURE0 + unit as u32);
                gl.bind_texture(glow::TEXTURE_2D, *texture);
            }
            gl.active_texture(self.active_texture);
            gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, self.unpack_buffer);
            for (p, v) in UNPACK_PARAMETERS.into_iter().zip(self.unpack) {
                gl.pixel_store_i32(p, v);
            }
            gl.viewport(
                self.viewport[0],
                self.viewport[1],
                self.viewport[2],
                self.viewport[3],
            );
            gl.scissor(
                self.scissor[0],
                self.scissor[1],
                self.scissor[2],
                self.scissor[3],
            );
            enable(glow::SCISSOR_TEST, self.scissor_test);
            enable(glow::DEPTH_TEST, self.depth_test);
            gl.depth_func(self.depth_func as u32);
            gl.depth_mask(self.depth_mask);
            enable(glow::BLEND, self.blend);
            gl.blend_func_separate(
                self.blend_func[0] as u32,
                self.blend_func[1] as u32,
                self.blend_func[2] as u32,
                self.blend_func[3] as u32,
            );
            enable(glow::CULL_FACE, self.cull_face);
            enable(glow::STENCIL_TEST, self.stencil_test);
            enable(glow::POLYGON_OFFSET_FILL, self.polygon_offset_fill);
            gl.polygon_offset(self.polygon_offset[0], self.polygon_offset[1]);
            let m = self.color_mask;
            gl.color_mask(m[0], m[1], m[2], m[3]);
            let c = self.clear_color;
            gl.clear_color(c[0], c[1], c[2], c[3]);
            gl.clear_depth_f32(self.clear_depth);
            if let Some([front, _]) = self.polygon_mode {
                // GL answers with two values (front, back); a core profile has one mode for both
                // faces and some drivers leave the second one 0, so only the first is written back.
                gl.polygon_mode(glow::FRONT_AND_BACK, front as u32);
                enable(MULTISAMPLE, self.multisample);
            }
            gl.blend_equation_separate(
                self.blend_equation[0] as u32,
                self.blend_equation[1] as u32,
            );
            gl.depth_range_f32(self.depth_range[0], self.depth_range[1]);
            for (i, cap) in CLEAN_CAPS.iter().enumerate() {
                enable(*cap, self.caps[i]);
            }
            if self.polygon_mode.is_some() {
                for (i, cap) in CLEAN_CAPS_DESKTOP.iter().enumerate() {
                    enable(*cap, self.caps[CLEAN_CAPS.len() + i]);
                }
            }
            if self.samplers {
                for (unit, sampler) in self.sampler_objects.iter().enumerate() {
                    gl.bind_sampler(unit as u32, *sampler);
                }
            }
        }
    }
}

/// Puts the switches a draw relies on into a known state (the saved copy brings them back).
///
/// # Safety
/// The context must be current.
pub(super) unsafe fn set_clean(gl: &glow::Context, es: bool) {
    // SAFETY: plain state calls on the current context.
    unsafe {
        for cap in CLEAN_CAPS {
            gl.disable(cap);
        }
        gl.blend_equation_separate(glow::FUNC_ADD, glow::FUNC_ADD);
        gl.depth_range_f32(0.0, 1.0);
        if !es {
            for cap in CLEAN_CAPS_DESKTOP {
                gl.disable(cap);
            }
            gl.enable(MULTISAMPLE);
            gl.polygon_mode(glow::FRONT_AND_BACK, glow::FILL);
        }
        if es || (gl.version().major, gl.version().minor) >= (3, 3) {
            for unit in 0..TEXTURE_UNITS as u32 {
                gl.bind_sampler(unit, None);
            }
        }
    }
}
