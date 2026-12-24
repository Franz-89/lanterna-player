//! The fragment shader of a host's pass on a real OpenGL context against the picture a save makes.
//! Windows only (a hidden window); without a context the test says so and passes.

use std::sync::atomic::AtomicBool;

use glow::HasContext;

use super::super::preview::{Decoded, Frame, View, uniforms};
use super::super::*;

// Shared with the tests of the model renderer, which use more of it.
#[allow(dead_code)]
#[path = "../../../../tests/common/wgl.rs"]
mod wgl;
use wgl::{Canvas, Context};

const SIZE: (u32, u32) = (90, 60);
const SURFACE: (u32, u32) = (160, 120);

const TRIANGLE: &str = "#version 150
void main() {
    vec2 at = vec2(gl_VertexID == 1 ? 3.0 : -1.0, gl_VertexID == 2 ? 3.0 : -1.0);
    gl_Position = vec4(at, 0.0, 1.0);
}";

fn picture() -> PixelBuf {
    let data = (0..SIZE.1)
        .flat_map(|y| {
            (0..SIZE.0).flat_map(move |x| {
                let wave = (f64::from(x) * 0.3 + f64::from(y) * 0.1).sin() * 40.0 + 128.0;
                [(x * 2 + 20) as u8, (y * 3 + 30) as u8, wave as u8]
            })
        })
        .collect();
    PixelBuf::new(SIZE.0, SIZE.1, 3, Samples::Eight(data)).unwrap()
}

fn rgba(picture: &PixelBuf) -> Vec<u8> {
    let Samples::Eight(data) = picture.samples() else {
        panic!("8 bits")
    };
    data.as_chunks::<3>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2], 255])
        .collect()
}

fn program(gl: &glow::Context) -> glow::Program {
    // SAFETY: the context is current on this thread.
    unsafe {
        let program = gl.create_program().unwrap();
        for (kind, source) in [
            (glow::VERTEX_SHADER, TRIANGLE.to_owned()),
            (glow::FRAGMENT_SHADER, edit_pass_glsl(false)),
        ] {
            let shader = gl.create_shader(kind).unwrap();
            gl.shader_source(shader, &source);
            gl.compile_shader(shader);
            let log = gl.get_shader_info_log(shader);
            assert!(gl.get_shader_compile_status(shader), "{log}");
            gl.attach_shader(program, shader);
        }
        gl.link_program(program);
        let log = gl.get_program_info_log(program);
        assert!(gl.get_program_link_status(program), "{log}");
        program
    }
}

/// A texture for `unit`, as [`EditPass`] says it must be.
fn texture(gl: &glow::Context, unit: u32, format: (u32, u32), size: (u32, u32), data: &[u8]) {
    // SAFETY: the context is current; `data` has the size of the texture.
    unsafe {
        gl.active_texture(glow::TEXTURE0 + unit);
        gl.bind_texture(glow::TEXTURE_2D, Some(gl.create_texture().unwrap()));
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            format.0 as i32,
            size.0 as i32,
            size.1 as i32,
            0,
            glow::RGBA,
            format.1,
            glow::PixelUnpackData::Slice(Some(data)),
        );
        for (name, value) in [
            (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
            (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
            (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
            (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
        ] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, name, value as i32);
        }
    }
}

/// The surface with `frame` on it, first row at the top.
fn draw(context: &Context, frame: &Frame, view: &View, pixels: &[u8]) -> Vec<u8> {
    let gl = &context.gl;
    let surface = Canvas::new(gl, SURFACE.0, SURFACE.1);
    let program = program(gl);
    texture(
        gl,
        0,
        (glow::RGBA8, glow::UNSIGNED_BYTE),
        frame.pass_picture(),
        pixels,
    );
    let table: Vec<u8> = frame
        .curve_table()
        .iter()
        .flat_map(|v| v.to_ne_bytes())
        .collect();
    let format = (glow::RGBA16, glow::UNSIGNED_SHORT);
    texture(gl, 1, format, (CURVE_TABLE_SIZE as u32, 1), &table);
    // SAFETY: the context is current on this thread.
    unsafe {
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(surface.fbo));
        gl.viewport(0, 0, SURFACE.0 as i32, SURFACE.1 as i32);
        gl.use_program(Some(program));
        let place = |name: &str| gl.get_uniform_location(program, name);
        gl.uniform_1_i32(place("uTex").as_ref(), 0);
        gl.uniform_1_i32(place("uCurves").as_ref(), 1);
        gl.uniform_2_f32(
            place("uTarget").as_ref(),
            SURFACE.0 as f32,
            SURFACE.1 as f32,
        );
        gl.uniform_1_f32(place("uFlip").as_ref(), 1.0);
        for (name, value) in uniforms(frame.pass_numbers(view)) {
            gl.uniform_1_f32(place(name).as_ref(), value);
        }
        let triangle = gl.create_vertex_array().unwrap();
        gl.bind_vertex_array(Some(triangle));
        gl.draw_arrays(glow::TRIANGLES, 0, 3);
        assert_eq!(gl.get_error(), glow::NO_ERROR);
    }
    let drawn = surface.read(gl);
    surface.delete(gl);
    drawn
}

#[test]
fn the_pass_of_a_host_gives_the_pixels_of_a_save() {
    let context = match Context::new() {
        Ok(context) => context,
        Err(e) => return eprintln!("SKIPPED: {e}"),
    };
    let (space, source) = (ColorSpace::srgb(), picture());
    let part = Crop {
        x: 0.2,
        y: 0.1,
        width: 0.5,
        height: 0.6,
    };
    let coloured = Adjustments {
        exposure: 0.4,
        temperature: 0.3,
        saturation: 0.3,
        red: Curve::new(&[(0.0, 0.0), (0.5, 0.6), (1.0, 1.0)]),
        vignette: 0.7,
        ..Adjustments::default()
    };
    for a in [
        Adjustments::default(),
        coloured.clone(),
        Adjustments {
            turns: 1,
            crop: part,
            ..coloured.clone()
        },
        Adjustments {
            turns: 2,
            mirror: true,
            ..Adjustments::default()
        },
        Adjustments {
            straighten: 8.0,
            crop: largest_crop(8.0, SIZE.0, SIZE.1),
            ..coloured
        },
    ] {
        let frame = Frame {
            adjustments: &a,
            space: &space,
            source: SIZE,
            decoded: Decoded {
                size: SIZE,
                orientation: 1,
                turned: 0,
                converted: false,
            },
            base_turns: 0,
            whole: false,
            compare: false,
            alpha: false,
        };
        let saved = Chain::new(&a, &space, SIZE)
            .render(&source, &AtomicBool::new(false))
            .unwrap();
        let (w, h) = (saved.width(), saved.height());
        assert_eq!(frame.size(), (w, h));
        // At its own size, away from the corner.
        let (left, top) = (21, 13);
        let view = View {
            picture: [f64::from(left), f64::from(top), f64::from(w), f64::from(h)],
            surface: (f64::from(SURFACE.0), f64::from(SURFACE.1)),
        };
        let drawn = draw(&context, &frame, &view, &rgba(&source));
        let wanted = rgba(&saved);
        let at = |x: u32, y: u32| &drawn[((y * SURFACE.0 + x) * 4) as usize..][..3];
        assert_eq!(at(left - 1, top + 5), [0, 0, 0], "beside the picture");
        assert_eq!(at(left + w, top + 5), [0, 0, 0]);
        for y in 0..h {
            for x in 0..w {
                let want = &wanted[((y * w + x) * 4) as usize..][..3];
                let got = at(left + x, top + y);
                let off = got.iter().zip(want).map(|(a, b)| a.abs_diff(*b)).max();
                assert!(off <= Some(2), "{a:?} at {x},{y}: {got:?} {want:?}");
            }
        }
    }
}
