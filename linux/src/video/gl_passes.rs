//! The passes of the app on a software GL context (llvmpipe in CI): the sphere pass as the video
//! paths use it (the wrapper in `view360::sphere` over core's pass) and the edit preview pass of
//! `lanterna_core::gl_pass`. A synthetic picture goes through each, the result is compared with a
//! reference picture kept in `core/tests/fixtures/gl_pass/linux` (see `gl_test::assert_matches_reference`),
//! and the GL state each pass must give back is checked. Desktop GL 3.2 core and OpenGL ES 3.0 both
//! run. The pictures are saved for a person to look at (see `gl_test::output_dir`), also when a
//! comparison fails.

use std::ffi::c_void;

use lanterna_core::gl_pass::{
    CHECK_CELLS, EditPreviewPass, Format, Rows, SphereCheck, SpherePass, edit_checks,
    edit_pass_for_checks, sphere_checks, sphere_source_size,
};
use lanterna_core::image::edit::Adjustments;
use lanterna_core::video360::projection::{IDENTITY, Rotation};
use lanterna_core::video360::shader::SphereUniforms;
use lanterna_core::video360::view360::level_rotation;

use super::gl_test::*;
use crate::view360::sphere::SpherePass as AppSpherePass;

const TARGET: (i32, i32) = (320, 160);

/// The rotation that levels the picture of a check, as the player hands it (the identity when the
/// picture has none).
fn level_of(check: &SphereCheck) -> Rotation {
    level_rotation(&check.projection, true).unwrap_or(IDENTITY)
}

fn proc(context: &TestContext) -> impl FnMut(&str) -> *const c_void + '_ {
    |name| context.loader.address(name) as *const c_void
}

/// The sphere pass of the app draws the synthetic picture through its `flat` closure, as mpv would,
/// and projects it. A stereo picture is one eye, as mpv crops it.
fn app_sphere(context: &TestContext, case: &SphereCheck, video: (u32, u32)) -> Vec<u8> {
    let gl = &context.gl;
    let canvas = Canvas::new(gl, TARGET);
    let mut pass = AppSpherePass::new(&context.loader).expect("the pass");
    pass.render(
        (case.view, case.projection, level_of(case)),
        video,
        canvas.fbo as i32,
        TARGET,
        case.flip,
        |fbo, w, h| {
            paint_cells(gl, &borrowed_canvas(fbo as u32, (w, h)));
            Ok(())
        },
    )
    .expect("the pass draws");
    let pixels = canvas.read(gl);
    pass.free();
    canvas.delete(gl);
    pixels
}

#[test]
fn every_view_of_the_sphere_pass_matches_its_reference() {
    for flavour in Flavour::ALL {
        let Some(context) = context_or_skip(flavour) else {
            continue;
        };
        for case in sphere_checks() {
            // Every sample plays as one 1920 x 960 picture; the cubemap has its own size.
            let pixels = app_sphere(&context, &case, (1920, 960));
            let name = format!("sphere-{}", case.name);
            assert_matches_reference(&name, flavour, TARGET, &pixels);
            assert!(
                colours_in(&pixels) >= 3,
                "{name}: the picture shows almost nothing"
            );
            if case.name == "equirect" {
                // Looking 20 degrees right and 25 up: the blue cell of the top row.
                let centre = pixel(&pixels, TARGET.0, TARGET.0 / 2, TARGET.1 / 2);
                let want = CHECK_CELLS[0][2];
                assert!(
                    (0..3).all(|k| centre[k].abs_diff(want[k]) <= 8),
                    "{name}: the middle is {centre:?}, wanted {want:?}"
                );
            }
        }
    }
}

#[test]
fn the_sphere_pass_of_the_app_frees_its_picture_on_request() {
    for flavour in Flavour::ALL {
        let Some(context) = context_or_skip(flavour) else {
            continue;
        };
        let gl = &context.gl;
        let case = &sphere_checks()[0];
        let canvas = Canvas::new(gl, TARGET);
        let mut pass = AppSpherePass::new(&context.loader).expect("the pass");
        assert!(!pass.has_target(), "{}", flavour.name());
        let draw = |pass: &mut AppSpherePass| {
            pass.render(
                (case.view, case.projection, level_of(case)),
                (1920, 960),
                canvas.fbo as i32,
                TARGET,
                false,
                |fbo, w, h| {
                    paint_cells(gl, &borrowed_canvas(fbo as u32, (w, h)));
                    Ok(())
                },
            )
        };
        draw(&mut pass).expect("the first draw");
        assert!(pass.has_target(), "{}", flavour.name());
        pass.release_target();
        assert!(!pass.has_target(), "{}", flavour.name());
        // A draw makes the picture again; a new file generation leaves a working pass as it is.
        draw(&mut pass).expect("the draw after the release");
        pass.sync_generation(1);
        assert!(!pass.is_broken(), "{}", flavour.name());
        pass.free();
        canvas.delete(gl);
    }
}

/// The values the state checks compare.
#[derive(Debug, PartialEq)]
struct State {
    framebuffer: i32,
    viewport: [i32; 4],
    program: i32,
    vao: i32,
    active: i32,
    units: [i32; 3],
    caps: [bool; 4],
}

fn state(gl: &Gl) -> State {
    let get = |name: u32| {
        let mut v = [0i32; 4];
        // SAFETY: the context is current; `v` holds the most any of these queries writes.
        unsafe { (gl.get_integerv)(name, v.as_mut_ptr()) };
        v
    };
    let active = get(0x84E0)[0];
    let units = [0u32, 1, 2].map(|unit| {
        // SAFETY: the context is current.
        unsafe { (gl.active_texture)(0x84C0 + unit) };
        get(0x8069)[0]
    });
    // SAFETY: the context is current.
    unsafe { (gl.active_texture)(active as u32) };
    State {
        framebuffer: get(0x8CA6)[0],
        viewport: get(0x0BA2),
        program: get(0x8B8D)[0],
        vao: get(0x85B5)[0],
        active,
        units,
        // BLEND, DEPTH_TEST, SCISSOR_TEST, CULL_FACE.
        caps: [0x0BE2, 0x0B71, 0x0C11, 0x0B44].map(|cap| {
            // SAFETY: the context is current.
            unsafe { (gl.is_enabled)(cap) != 0 }
        }),
    }
}

/// Puts the context in a state unlike the passes' own.
fn disturb(gl: &Gl, canvas: &Canvas) {
    let (mut texture, mut vao) = (0, 0);
    // SAFETY: the context is current; the objects are the test's and live as long as the context.
    unsafe {
        (gl.gen_textures)(1, &mut texture);
        (gl.active_texture)(0x84C1);
        (gl.bind_texture)(0x0DE1, texture);
        (gl.active_texture)(0x84C2);
        (gl.gen_vertex_arrays)(1, &mut vao);
        (gl.bind_vertex_array)(vao);
        (gl.bind_framebuffer)(0x8D40, canvas.fbo);
        (gl.viewport)(3, 5, 7, 9);
        (gl.enable)(0x0BE2);
        (gl.enable)(0x0C11);
        (gl.enable)(0x0B44);
        (gl.scissor)(0, 0, 4, 4);
    }
}

#[test]
fn the_sphere_pass_gives_the_gl_state_back() {
    for flavour in Flavour::ALL {
        let Some(context) = context_or_skip(flavour) else {
            continue;
        };
        let gl = &context.gl;
        let case = &sphere_checks()[0];
        let canvas = Canvas::new(gl, TARGET);
        disturb(gl, &canvas);
        let before = state(gl);
        let u = SphereUniforms::new(&case.view, &case.projection, level_of(case), true);
        // SAFETY: the context is current on this thread and `proc` answers for it.
        unsafe {
            let mut pass = SpherePass::new(proc(&context), Rows::Either).expect("the pass");
            let source = sphere_source_size(&case.projection, (1920, 960), TARGET);
            let offscreen = pass.prepare(source, Format::Rgba8).expect("prepare");
            assert_eq!(state(gl), before, "{}: after prepare", flavour.name());
            paint_cells(gl, &borrowed_canvas(offscreen.fbo, offscreen.size));
            let mid = state(gl);
            pass.draw(&u, canvas.fbo, TARGET, false).expect("draw");
            assert_eq!(state(gl), mid, "{}: after draw", flavour.name());
            pass.free();
            assert_eq!(state(gl), mid, "{}: after free", flavour.name());
        }
    }
}

const SURFACE: (i32, i32) = (128, 128);

#[test]
fn every_edit_of_the_edit_pass_matches_its_reference() {
    for flavour in Flavour::ALL {
        let Some(context) = context_or_skip(flavour) else {
            continue;
        };
        let gl = &context.gl;
        for (label, adjustments) in edit_checks() {
            for flip in [false, true] {
                let data = edit_pass_for_checks(
                    (64, 64),
                    &adjustments,
                    (SURFACE.0 as u32, SURFACE.1 as u32),
                );
                let name = format!("edit-{label}{}", if flip { "-flip" } else { "" });
                let canvas = Canvas::new(gl, SURFACE);
                // SAFETY: the context is current on this thread and `proc` answers for it.
                let pixels = unsafe {
                    let mut pass = EditPreviewPass::new(proc(&context)).expect("the pass");
                    let offscreen = pass.prepare(&data, Format::Rgba8).expect("prepare");
                    paint_cells(gl, &borrowed_canvas(offscreen.fbo, offscreen.size));
                    pass.draw(&data, canvas.fbo, SURFACE, flip).expect("draw");
                    pass.free();
                    canvas.read(gl)
                };
                assert_matches_reference(&name, flavour, SURFACE, &pixels);
                assert!(
                    colours_in(&pixels) >= 2,
                    "{name}: the picture shows nothing"
                );
                canvas.delete(gl);
            }
        }
        // A neutral edit leaves the cells where they are: the top left cell is the red one, in
        // the readback's last rows when the first row is the bottom.
        let data = edit_pass_for_checks((64, 64), &Adjustments::default(), (128, 128));
        let canvas = Canvas::new(gl, SURFACE);
        // SAFETY: as above.
        let pixels = unsafe {
            let mut pass = EditPreviewPass::new(proc(&context)).expect("the pass");
            let offscreen = pass.prepare(&data, Format::Rgba8).expect("prepare");
            paint_cells(gl, &borrowed_canvas(offscreen.fbo, offscreen.size));
            pass.draw(&data, canvas.fbo, SURFACE, false).expect("draw");
            pass.free();
            canvas.read(gl)
        };
        let top_left = pixel(&pixels, SURFACE.0, 16, SURFACE.1 - 20);
        let want = CHECK_CELLS[0][0];
        assert!(
            (0..3).all(|k| top_left[k].abs_diff(want[k]) <= 4),
            "{}: the top left is {top_left:?}, wanted {want:?}",
            flavour.name()
        );
    }
}

#[test]
fn the_edit_pass_gives_the_gl_state_back() {
    for flavour in Flavour::ALL {
        let Some(context) = context_or_skip(flavour) else {
            continue;
        };
        let gl = &context.gl;
        let data = edit_pass_for_checks((64, 64), &Adjustments::default(), (128, 128));
        let canvas = Canvas::new(gl, SURFACE);
        disturb(gl, &canvas);
        let before = state(gl);
        // SAFETY: the context is current on this thread and `proc` answers for it.
        unsafe {
            let mut pass = EditPreviewPass::new(proc(&context)).expect("the pass");
            let offscreen = pass.prepare(&data, Format::Rgba8).expect("prepare");
            assert_eq!(state(gl), before, "{}: after prepare", flavour.name());
            paint_cells(gl, &borrowed_canvas(offscreen.fbo, offscreen.size));
            let mid = state(gl);
            pass.draw(&data, canvas.fbo, SURFACE, false).expect("draw");
            assert_eq!(state(gl), mid, "{}: after draw", flavour.name());
            // The next frame needs no GL call and gives the same picture.
            assert_eq!(
                pass.prepare(&data, Format::Rgba8).expect("prepare again"),
                offscreen
            );
            assert_eq!(
                state(gl),
                mid,
                "{}: after the second prepare",
                flavour.name()
            );
            pass.free();
        }
    }
}
