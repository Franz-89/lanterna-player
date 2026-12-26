//! The sphere pass and the edit preview pass of `gl_pass` on a real driver, against colours worked
//! out by hand: a flat picture painted with scissored clears goes in, the projected or edited
//! picture is read back. OpenGL 3.2 core, and OpenGL ES 3.0 where the driver gives it.
//!
//! Windows only (a hidden window with a WGL context). With no context available a test says so and
//! passes, so it is safe on a machine without a GPU.
#![cfg(windows)]
#![allow(unsafe_code)]

use glow::HasContext;
use lanterna_core::gl_pass::{
    CHECK_CELLS, EditPreviewPass, Format, Rows, SpherePass, edit_pass_for_checks, sphere_checks,
    sphere_source_size,
};
use lanterna_core::image::edit::{Adjustments, Crop, Curve};
use lanterna_core::video360::projection::{IDENTITY, ProjectionOverride, StereoLayout};
use lanterna_core::video360::shader::SphereUniforms;
use lanterna_core::video360::view360::level_rotation;
use lanterna_core::{Projection, ViewState};

#[allow(dead_code)]
#[path = "common/wgl.rs"]
mod wgl;
use wgl::{Canvas, Context};

type Rgba = [u8; 4];

/// Runs `check` on every kind of context the driver gives: desktop 3.2 core, and ES 3.0.
fn on_every_context(check: impl Fn(&str, &Context)) {
    type Make = fn() -> Result<Context, String>;
    // One at a time: a second context made while the first lives would take its place as current.
    for (name, make) in [
        ("GL 3.2 core", Context::new as Make),
        ("ES 3.0", Context::new_es as Make),
    ] {
        match make() {
            Ok(context) => check(name, &context),
            Err(e) => eprintln!("{name}: no context ({e}), not checked"),
        }
    }
}

/// Fills `rect` (x, y, width, height from the first row) of the framebuffer `fbo` with `colour`.
fn paint(gl: &glow::Context, fbo: u32, rect: (i32, i32, i32, i32), colour: [u8; 3]) {
    // SAFETY: the context is current; the framebuffer is the test's.
    unsafe {
        gl.bind_framebuffer(glow::FRAMEBUFFER, framebuffer(fbo));
        gl.enable(glow::SCISSOR_TEST);
        gl.scissor(rect.0, rect.1, rect.2, rect.3);
        let [r, g, b] = colour.map(|c| f32::from(c) / 255.0);
        gl.clear_color(r, g, b, 1.0);
        gl.clear(glow::COLOR_BUFFER_BIT);
        gl.disable(glow::SCISSOR_TEST);
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
    }
}

fn framebuffer(id: u32) -> Option<glow::Framebuffer> {
    std::num::NonZeroU32::new(id).map(glow::NativeFramebuffer)
}

fn at(pixels: &[u8], width: u32, x: u32, row: u32) -> Rgba {
    let i = ((row * width + x) * 4) as usize;
    pixels[i..i + 4].try_into().unwrap()
}

#[track_caller]
fn expect(got: Rgba, want: [u8; 3], tolerance: i32, what: &str) {
    let close = (0..3).all(|k| (i32::from(got[k]) - i32::from(want[k])).abs() <= tolerance);
    assert!(
        close,
        "{what}: got {got:?}, wanted {want:?} (+-{tolerance})"
    );
}

/// The values the checks of the GL state compare.
#[derive(Debug, PartialEq)]
struct Snapshot {
    draw_fbo: Option<glow::Framebuffer>,
    read_fbo: Option<glow::Framebuffer>,
    viewport: [i32; 4],
    program: Option<glow::Program>,
    vao: Option<glow::VertexArray>,
    active: i32,
    units: [Option<glow::Texture>; 3],
    caps: [bool; 4],
}

fn snapshot(gl: &glow::Context) -> Snapshot {
    // SAFETY: plain queries on the current context; the active unit is put back.
    unsafe {
        let mut viewport = [0; 4];
        gl.get_parameter_i32_slice(glow::VIEWPORT, &mut viewport);
        let active = gl.get_parameter_i32(glow::ACTIVE_TEXTURE);
        let units = [0, 1, 2].map(|unit| {
            gl.active_texture(glow::TEXTURE0 + unit);
            gl.get_parameter_texture(glow::TEXTURE_BINDING_2D)
        });
        gl.active_texture(active as u32);
        Snapshot {
            draw_fbo: gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING),
            read_fbo: gl.get_parameter_framebuffer(glow::READ_FRAMEBUFFER_BINDING),
            viewport,
            program: gl.get_parameter_program(glow::CURRENT_PROGRAM),
            vao: gl.get_parameter_vertex_array(glow::VERTEX_ARRAY_BINDING),
            active,
            units,
            caps: [
                glow::BLEND,
                glow::DEPTH_TEST,
                glow::SCISSOR_TEST,
                glow::CULL_FACE,
            ]
            .map(|cap| gl.is_enabled(cap)),
        }
    }
}

/// Puts the context in a state unlike the passes' own, so that a pass that forgets to give it back
/// shows.
fn disturb(gl: &glow::Context, canvas: &Canvas) -> glow::Texture {
    // SAFETY: the context is current; the objects are the test's.
    unsafe {
        let texture = gl.create_texture().unwrap();
        gl.active_texture(glow::TEXTURE1);
        gl.bind_texture(glow::TEXTURE_2D, Some(texture));
        gl.active_texture(glow::TEXTURE2);
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(canvas.fbo));
        gl.viewport(3, 5, 7, 9);
        gl.enable(glow::BLEND);
        gl.enable(glow::SCISSOR_TEST);
        gl.enable(glow::CULL_FACE);
        gl.scissor(0, 0, 4, 4);
        texture
    }
}

const PICTURE: (i32, i32) = (512, 256);
const TARGET: (u32, u32) = (320, 160);

/// The flat equirectangular picture: red ahead (the middle quarter), green to the right, yellow to
/// the left, blue behind (both edges). The first rows of the framebuffer are the top of the picture
/// as mpv draws it, so the top half of the red quarter is full red and the bottom half half red.
fn paint_sphere_picture(gl: &glow::Context, fbo: u32) {
    let (w, h) = PICTURE;
    let band = |from: f64, to: f64| {
        (
            (from * f64::from(w)) as i32,
            ((to - from) * f64::from(w)) as i32,
        )
    };
    let columns = [
        (0.0, 0.125, [0, 0, 255]),
        (0.125, 0.375, [255, 255, 0]),
        (0.375, 0.625, [255, 0, 0]),
        (0.625, 0.875, [0, 255, 0]),
        (0.875, 1.0, [0, 0, 255]),
    ];
    for (from, to, colour) in columns {
        let (x, width) = band(from, to);
        paint(gl, fbo, (x, 0, width, h), colour);
        if colour == [255, 0, 0] {
            paint(gl, fbo, (x, h / 2, width, h / 2), [128, 0, 0]);
        }
    }
}

fn equirectangular() -> Projection {
    ProjectionOverride::Equirectangular {
        stereo: StereoLayout::Mono,
    }
    .to_projection()
}

fn look(yaw: f64) -> ViewState {
    look_up(yaw, 0.0)
}

/// Looks `pitch` degrees up, so that the middle of the view is clear of the line between the
/// halves of the picture.
fn look_up(yaw: f64, pitch: f64) -> ViewState {
    ViewState {
        yaw,
        pitch,
        roll: 0.0,
        fov: 90.0,
    }
}

/// Draws the picture through a new pass and reads the target back (first row at the bottom).
fn project(context: &Context, rows: Rows, format: Format, view: ViewState, flip: bool) -> Vec<u8> {
    let gl = &context.gl;
    let p = equirectangular();
    let u = SphereUniforms::new(&view, &p, IDENTITY, false);
    let canvas = Canvas::new(gl, TARGET.0, TARGET.1);
    // SAFETY: the context is current on this thread.
    unsafe {
        let mut pass = SpherePass::new(context.proc(), rows).expect("a pass");
        let video = sphere_source_size(&p, (PICTURE.0 as u32, PICTURE.1 as u32), (1, 1));
        let offscreen = pass.prepare(video, format).expect("offscreen picture");
        assert_eq!(offscreen.size, PICTURE);
        paint_sphere_picture(gl, offscreen.fbo);
        pass.draw(&u, canvas.id(), (TARGET.0 as i32, TARGET.1 as i32), flip)
            .expect("draw");
        let pixels = canvas.read(gl);
        pass.free();
        canvas.delete(gl);
        pixels
    }
}

#[test]
fn the_sphere_pass_shows_the_face_the_view_looks_at() {
    on_every_context(|name, context| {
        let centre = |yaw: f64| {
            let pixels = project(
                context,
                Rows::Either,
                Format::Rgba8,
                look_up(yaw, 20.0),
                false,
            );
            at(&pixels, TARGET.0, TARGET.0 / 2, TARGET.1 / 2)
        };
        expect(centre(0.0), [255, 0, 0], 8, &format!("{name}: ahead"));
        expect(centre(90.0), [0, 255, 0], 8, &format!("{name}: right"));
        expect(centre(-90.0), [255, 255, 0], 8, &format!("{name}: left"));
        expect(centre(180.0), [0, 0, 255], 8, &format!("{name}: behind"));
    });
}

#[test]
fn the_offscreen_picture_stays_under_the_cap_the_host_sets() {
    on_every_context(|name, context| {
        // SAFETY: the context is current on this thread.
        unsafe {
            let mut pass = SpherePass::new(context.proc(), Rows::BottomUp)
                .expect("a pass")
                .with_max_side(64);
            let offscreen = pass.prepare((200, 100), Format::Rgba8).expect("offscreen");
            assert_eq!(offscreen.size, (64, 32), "{name}");
            pass.free();
            // A cap above the context's limit leaves the limit in charge.
            let mut pass = SpherePass::new(context.proc(), Rows::BottomUp)
                .expect("a pass")
                .with_max_side(i32::MAX);
            let offscreen = pass.prepare((20_000, 100), Format::Rgba8);
            if let Ok(o) = offscreen {
                assert_eq!(o.size.0, gl_limit(context).min(20_000), "{name}");
            }
            pass.free();
        }
    });
}

fn gl_limit(context: &Context) -> i32 {
    // SAFETY: the context is current on this thread.
    unsafe { context.gl.get_parameter_i32(glow::MAX_TEXTURE_SIZE) }
}

#[test]
fn the_flip_decides_which_row_is_the_top_of_the_picture() {
    on_every_context(|name, context| {
        for rows in [Rows::BottomUp, Rows::Either] {
            let column = TARGET.0 / 2;
            let bottom_up = project(context, rows, Format::Rgba8, look(0.0), false);
            // The first row read is the bottom of the view: the lower half of the picture.
            expect(
                at(&bottom_up, TARGET.0, column, 2),
                [128, 0, 0],
                8,
                &format!("{name} {rows:?}: bottom row"),
            );
            expect(
                at(&bottom_up, TARGET.0, column, TARGET.1 - 3),
                [255, 0, 0],
                8,
                &format!("{name} {rows:?}: top row"),
            );
            if rows == Rows::Either {
                let flipped = project(context, rows, Format::Rgba8, look(0.0), true);
                expect(
                    at(&flipped, TARGET.0, column, 2),
                    [255, 0, 0],
                    8,
                    &format!("{name}: flipped, first row"),
                );
            }
        }
    });
}

#[test]
fn the_sphere_pass_draws_into_a_half_float_picture_when_the_context_can() {
    on_every_context(|name, context| {
        let gl = &context.gl;
        let p = equirectangular();
        let u = SphereUniforms::new(&look_up(0.0, 20.0), &p, IDENTITY, false);
        let canvas = Canvas::new(gl, TARGET.0, TARGET.1);
        // SAFETY: the context is current on this thread.
        unsafe {
            let mut pass = SpherePass::new(context.proc(), Rows::Either).expect("a pass");
            match pass.prepare((PICTURE.0 as u32, PICTURE.1 as u32), Format::Rgba16f) {
                Ok(offscreen) => {
                    paint_sphere_picture(gl, offscreen.fbo);
                    pass.draw(&u, canvas.id(), (TARGET.0 as i32, TARGET.1 as i32), false)
                        .unwrap();
                    let pixels = canvas.read(gl);
                    expect(
                        at(&pixels, TARGET.0, TARGET.0 / 2, TARGET.1 / 2),
                        [255, 0, 0],
                        8,
                        &format!("{name}: half float"),
                    );
                }
                Err(e) => {
                    eprintln!("{name}: no half-float target ({e}), not checked");
                    assert!(pass.is_broken());
                    pass.retry();
                    assert!(!pass.is_broken());
                }
            }
            pass.free();
            canvas.delete(gl);
        }
    });
}

#[test]
fn the_sphere_pass_gives_the_gl_state_back() {
    on_every_context(|name, context| {
        let gl = &context.gl;
        let p = equirectangular();
        let u = SphereUniforms::new(&look(0.0), &p, IDENTITY, false);
        let canvas = Canvas::new(gl, TARGET.0, TARGET.1);
        let spare = disturb(gl, &canvas);
        let before = snapshot(gl);
        // SAFETY: the context is current on this thread.
        unsafe {
            let mut pass = SpherePass::new(context.proc(), Rows::Either).expect("a pass");
            let offscreen = pass
                .prepare((PICTURE.0 as u32, PICTURE.1 as u32), Format::Rgba8)
                .unwrap();
            assert_eq!(snapshot(gl), before, "{name}: after prepare");
            paint_sphere_picture(gl, offscreen.fbo);
            let mid = snapshot(gl);
            pass.draw(&u, canvas.id(), (TARGET.0 as i32, TARGET.1 as i32), false)
                .unwrap();
            assert_eq!(snapshot(gl), mid, "{name}: after draw");
            pass.free();
            assert_eq!(snapshot(gl), mid, "{name}: after free");
            gl.delete_texture(spare);
            canvas.delete(gl);
        }
    });
}

const SURFACE: (u32, u32) = (128, 128);

/// A picture of four colours: top left red, top right blue, bottom left green, bottom right
/// yellow, "top" being the first rows as mpv draws it.
fn paint_quadrants(gl: &glow::Context, fbo: u32, (w, h): (i32, i32)) {
    for (x, y, colour) in [
        (0, 0, [230, 40, 40]),
        (w / 2, 0, [30, 60, 220]),
        (0, h / 2, [40, 200, 60]),
        (w / 2, h / 2, [230, 220, 40]),
    ] {
        paint(gl, fbo, (x, y, w / 2, h / 2), colour);
    }
}

/// Edits the quadrants with `adjustments` and reads the surface back (first row at the bottom).
fn edit(context: &Context, adjustments: &Adjustments, flip: bool) -> Vec<u8> {
    let gl = &context.gl;
    let data = edit_pass_for_checks((64, 64), adjustments, SURFACE);
    let canvas = Canvas::new(gl, SURFACE.0, SURFACE.1);
    // SAFETY: the context is current on this thread.
    unsafe {
        let mut pass = EditPreviewPass::new(context.proc()).expect("a pass");
        let offscreen = pass
            .prepare(&data, Format::Rgba8)
            .expect("offscreen picture");
        assert_eq!(offscreen.size, (64, 64));
        paint_quadrants(gl, offscreen.fbo, offscreen.size);
        pass.draw(
            &data,
            canvas.id(),
            (SURFACE.0 as i32, SURFACE.1 as i32),
            flip,
        )
        .expect("draw");
        let pixels = canvas.read(gl);
        pass.free();
        canvas.delete(gl);
        pixels
    }
}

/// The surface pixel in the middle of quadrant (`right`, `top`) of a picture seen from the first
/// row up.
fn quadrant(pixels: &[u8], right: bool, upper_in_readback: bool) -> Rgba {
    let x = if right { 96 } else { 32 };
    let row = if upper_in_readback { 96 } else { 32 };
    at(pixels, SURFACE.0, x, row)
}

#[test]
fn an_unedited_picture_passes_through_with_its_quadrants_in_place() {
    on_every_context(|name, context| {
        let plain = Adjustments::default();
        // First row at the bottom of the picture: the green and yellow quadrants come first.
        let up = edit(context, &plain, false);
        expect(
            quadrant(&up, false, false),
            [40, 200, 60],
            4,
            &format!("{name}: bottom left"),
        );
        expect(
            quadrant(&up, true, false),
            [230, 220, 40],
            4,
            &format!("{name}: bottom right"),
        );
        expect(
            quadrant(&up, false, true),
            [230, 40, 40],
            4,
            &format!("{name}: top left"),
        );
        expect(
            quadrant(&up, true, true),
            [30, 60, 220],
            4,
            &format!("{name}: top right"),
        );
        let down = edit(context, &plain, true);
        expect(
            quadrant(&down, false, false),
            [230, 40, 40],
            4,
            &format!("{name}: flipped, first row"),
        );
        expect(
            quadrant(&down, true, true),
            [230, 220, 40],
            4,
            &format!("{name}: flipped, last row"),
        );
    });
}

#[test]
fn removing_the_saturation_makes_every_quadrant_grey() {
    on_every_context(|name, context| {
        let grey = Adjustments {
            saturation: -1.0,
            ..Adjustments::default()
        };
        let pixels = edit(context, &grey, false);
        for (right, upper) in [(false, false), (true, false), (false, true), (true, true)] {
            let p = quadrant(&pixels, right, upper);
            let spread = p[..3].iter().max().unwrap() - p[..3].iter().min().unwrap();
            assert!(spread <= 4, "{name}: not grey: {p:?}");
        }
    });
}

#[test]
fn an_inverting_curve_turns_every_value_over() {
    on_every_context(|name, context| {
        let inverted = Adjustments {
            master: Curve::new(&[(0.0, 1.0), (1.0, 0.0)]),
            ..Adjustments::default()
        };
        let pixels = edit(context, &inverted, false);
        // Top left of the picture, red (230, 40, 40) as drawn.
        expect(
            quadrant(&pixels, false, true),
            [25, 215, 215],
            6,
            &format!("{name}: inverted"),
        );
    });
}

#[test]
fn a_crop_fills_the_surface_with_what_is_left() {
    on_every_context(|name, context| {
        let right_half = Adjustments {
            crop: Crop {
                x: 0.5,
                y: 0.0,
                width: 0.5,
                height: 1.0,
            },
            ..Adjustments::default()
        };
        let pixels = edit(context, &right_half, false);
        // The right half: blue above, yellow below.
        expect(
            quadrant(&pixels, false, true),
            [30, 60, 220],
            6,
            &format!("{name}: crop, top"),
        );
        expect(
            quadrant(&pixels, true, false),
            [230, 220, 40],
            6,
            &format!("{name}: crop, bottom"),
        );
    });
}

#[test]
fn the_edit_pass_gives_the_gl_state_back() {
    on_every_context(|name, context| {
        let gl = &context.gl;
        let data = edit_pass_for_checks((64, 64), &Adjustments::default(), SURFACE);
        let canvas = Canvas::new(gl, SURFACE.0, SURFACE.1);
        let spare = disturb(gl, &canvas);
        let before = snapshot(gl);
        // SAFETY: the context is current on this thread.
        unsafe {
            let mut pass = EditPreviewPass::new(context.proc()).expect("a pass");
            let offscreen = pass.prepare(&data, Format::Rgba8).unwrap();
            assert_eq!(snapshot(gl), before, "{name}: after prepare");
            paint_quadrants(gl, offscreen.fbo, offscreen.size);
            let mid = snapshot(gl);
            pass.draw(
                &data,
                canvas.id(),
                (SURFACE.0 as i32, SURFACE.1 as i32),
                false,
            )
            .unwrap();
            assert_eq!(snapshot(gl), mid, "{name}: after draw");
            pass.free();
            gl.delete_texture(spare);
            canvas.delete(gl);
        }
    });
}

/// Paints the eight cells of the checks (the first rows are the top of the picture).
fn paint_cells(gl: &glow::Context, fbo: u32, (w, h): (i32, i32)) {
    for (row, colours) in CHECK_CELLS.iter().enumerate() {
        for (column, colour) in colours.iter().enumerate() {
            let (x0, x1) = (column as i32 * w / 4, (column as i32 + 1) * w / 4);
            let (y0, y1) = (row as i32 * h / 2, (row as i32 + 1) * h / 2);
            paint(gl, fbo, (x0, y0, x1 - x0, y1 - y0), *colour);
        }
    }
}

#[test]
fn every_view_of_the_checks_shows_the_cells() {
    on_every_context(|name, context| {
        let gl = &context.gl;
        for check in sphere_checks() {
            let rotation = level_rotation(&check.projection, true).unwrap_or(IDENTITY);
            let u = SphereUniforms::new(&check.view, &check.projection, rotation, false);
            let canvas = Canvas::new(gl, TARGET.0, TARGET.1);
            // SAFETY: the context is current on this thread.
            let pixels = unsafe {
                let mut pass = SpherePass::new(context.proc(), Rows::Either).expect("a pass");
                let source = sphere_source_size(&check.projection, (1920, 960), (1, 1));
                let offscreen = pass.prepare(source, Format::Rgba8).expect("prepare");
                paint_cells(gl, offscreen.fbo, offscreen.size);
                pass.draw(
                    &u,
                    canvas.id(),
                    (TARGET.0 as i32, TARGET.1 as i32),
                    check.flip,
                )
                .expect("draw");
                let pixels = canvas.read(gl);
                pass.free();
                canvas.delete(gl);
                pixels
            };
            let mut seen = std::collections::HashSet::new();
            for p in pixels.chunks(4) {
                seen.insert([p[0] >> 4, p[1] >> 4, p[2] >> 4]);
            }
            assert!(
                seen.len() >= 3,
                "{name} {}: {} colours",
                check.name,
                seen.len()
            );
        }
    });
}

#[test]
fn a_second_prepare_with_the_same_input_returns_the_same_framebuffer() {
    on_every_context(|name, context| {
        let gl = &context.gl;
        let data = edit_pass_for_checks((64, 64), &Adjustments::default(), SURFACE);
        let video = (PICTURE.0 as u32, PICTURE.1 as u32);
        // SAFETY: the context is current on this thread.
        unsafe {
            let mut sphere = SpherePass::new(context.proc(), Rows::Either).expect("a pass");
            let first = sphere.prepare(video, Format::Rgba8).unwrap();
            let canvas = Canvas::new(gl, 16, 16);
            let spare = disturb(gl, &canvas);
            let before = snapshot(gl);
            assert_eq!(
                sphere.prepare(video, Format::Rgba8).unwrap(),
                first,
                "{name}"
            );
            assert_eq!(
                snapshot(gl),
                before,
                "{name}: the sphere pass touched the state"
            );
            let bigger = sphere
                .prepare((video.0 * 2, video.1 * 2), Format::Rgba8)
                .unwrap();
            assert_ne!(
                bigger.size, first.size,
                "{name}: a new size makes a new picture"
            );
            sphere.free();

            let mut edit = EditPreviewPass::new(context.proc()).expect("a pass");
            let first = edit.prepare(&data, Format::Rgba8).unwrap();
            assert_eq!(edit.prepare(&data, Format::Rgba8).unwrap(), first, "{name}");
            assert_eq!(
                snapshot(gl),
                before,
                "{name}: the edit pass touched the state"
            );
            edit.free();
            gl.delete_texture(spare);
            canvas.delete(gl);
        }
    });
}
