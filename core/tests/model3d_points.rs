//! The OpenGL renderer on clouds of points: pixel tests that need no files, and an ignored run over
//! the clouds in `samples/models/points` that writes PNGs and prints times and memory.
//!
//! Windows only (a hidden window with a WGL 3.2 core context, or ES 3.0). With no context every test
//! says so and passes.
//!
//! - `cargo test -p lanterna-core --test model3d_points -- --nocapture` runs the pixel tests.
//! - `LANTERNA_RENDER_OUT=<folder> cargo test -p lanterna-core --release --test model3d_points
//!   render_clouds -- --ignored --nocapture` renders the clouds (`LANTERNA_CLOUDS` names a file or
//!   folder of other ones).
#![cfg(windows)]
#![allow(unsafe_code)]

mod common;

use std::path::{Path, PathBuf};
use std::time::Instant;

use glow::HasContext;
use lanterna_core::model3d::gl::GlRenderer;
use lanterna_core::model3d::math::{Vec3, look_at, perspective};
use lanterna_core::model3d::{
    self, BACKGROUND, Bounds, CloudInfo, DepthRange, MOVING_BUDGET, ModelFormat, ModelFrame,
    ModelLayers, OrbitCamera, Point, Scene, UpAxis,
};

#[path = "common/wgl.rs"]
mod wgl;
use wgl::{Canvas, Context};

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];

fn pixel(pixels: &[u8], width: u32, x: u32, y_from_bottom: u32) -> [u8; 4] {
    let i = ((y_from_bottom * width + x) * 4) as usize;
    pixels[i..i + 4].try_into().unwrap()
}

fn near(a: [u8; 4], b: [u8; 3], tolerance: i32) -> bool {
    (0..3).all(|k| (i32::from(a[k]) - i32::from(b[k])).abs() <= tolerance)
}

fn background() -> [u8; 3] {
    BACKGROUND.map(|c| (c * 255.0 + 0.5) as u8)
}

fn point(position: [f32; 3], color: [u8; 3]) -> Point {
    Point::new(position, [color[0], color[1], color[2], 255], None)
}

fn cloud(points: Vec<Point>, size: f32) -> Scene {
    Scene {
        format: ModelFormat::Ply,
        vertices: vec![],
        indices: vec![],
        parts: vec![],
        materials: vec![],
        textures: vec![],
        bounds: Bounds::default(),
        up: UpAxis::Y,
        warnings: vec![],
        vertex_colors: false,
        points,
        cloud: CloudInfo {
            size,
            colors: true,
            ..CloudInfo::default()
        },
    }
}

/// Looks down -Z from z = 3 at the origin, 60 degrees, GL depth range.
fn front_frame(moving: bool) -> ModelFrame {
    let eye = [0.0, 0.0, 3.0];
    ModelFrame {
        view: look_at(Vec3::from_f32(eye), Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0)),
        projection: perspective(1.0, 1.0, 0.1, 20.0, DepthRange::MinusOneToOne),
        eye,
        light: [0.0, 0.0, 1.0],
        wireframe: false,
        layers: ModelLayers::ALL,
        point_budget: if moving { MOVING_BUDGET } else { usize::MAX },
    }
}

macro_rules! context_or_skip {
    () => {
        match Context::new() {
            Ok(context) => context,
            Err(why) => {
                eprintln!("SKIPPED: no OpenGL 3.2 context here ({why})");
                return;
            }
        }
    };
}

/// Draws `scene` in a 64 x 64 picture and returns the pixels.
fn draw(context: &Context, scene: &Scene, frame: &ModelFrame) -> Vec<u8> {
    let gl = &context.gl;
    let canvas = Canvas::new(gl, 64, 64);
    // SAFETY: the context is current on this thread for the whole test.
    unsafe {
        let mut renderer = GlRenderer::new(context.proc()).expect("renderer");
        renderer.set_scene(scene).expect("upload");
        renderer.draw(frame, canvas.id(), 64, 64).expect("draw");
        assert_eq!(gl.get_error(), glow::NO_ERROR);
        let pixels = canvas.read(gl);
        renderer.delete();
        canvas.delete(gl);
        pixels
    }
}

fn checks(context: &Context) {
    // At distance 3 and 60 degrees, one world unit is 64 / (2 * 3 * tan 30) = 18.5 pixels.
    let at = |x: f32, y: f32, z: f32, c| point([x, y, z], c);
    let p = draw(
        context,
        &cloud(vec![at(-0.8, 0.8, 0.0, RED)], 0.3),
        &front_frame(false),
    );
    // Upper left (rows are counted from the bottom).
    assert!(
        near(pixel(&p, 64, 32 - 15, 32 + 15), RED, 3),
        "{:?}",
        pixel(&p, 64, 17, 47)
    );
    assert!(near(pixel(&p, 64, 48, 16), background(), 1));

    // The nearer point wins in any order.
    for red_first in [true, false] {
        let (near_red, far_green) = (at(0.0, 0.0, 0.5, RED), at(0.0, 0.0, -0.5, GREEN));
        let points = if red_first {
            vec![near_red, far_green]
        } else {
            vec![far_green, near_red]
        };
        let p = draw(context, &cloud(points, 0.4), &front_frame(false));
        assert!(
            near(pixel(&p, 64, 32, 32), RED, 3),
            "{:?}",
            pixel(&p, 64, 32, 32)
        );
    }

    // A moving view draws a prefix of an even order; at rest everything.
    let n = 2 * MOVING_BUDGET + 4;
    let points: Vec<Point> = (0..n)
        .map(|i| {
            if i < MOVING_BUDGET {
                at(-0.6, 0.0, 0.0, RED)
            } else {
                at(0.6, 0.0, 0.0, GREEN)
            }
        })
        .collect();
    let scene = cloud(points, 0.3);
    let moving = draw(context, &scene, &front_frame(true));
    assert!(near(pixel(&moving, 64, 32 - 11, 32), RED, 3));
    assert!(near(pixel(&moving, 64, 32 + 11, 32), background(), 1));
    let rest = draw(context, &scene, &front_frame(false));
    assert!(near(pixel(&rest, 64, 32 + 11, 32), GREEN, 3));
}

#[test]
fn points_land_where_they_should_and_the_nearer_one_wins() {
    checks(&context_or_skip!());
}

#[test]
fn the_same_on_an_opengl_es_context() {
    match Context::new_es() {
        Ok(context) => checks(&context),
        Err(why) => eprintln!("SKIPPED: no OpenGL ES 3.0 context here ({why})"),
    }
}

#[test]
fn a_wireframe_frame_still_shows_a_cloud() {
    let context = context_or_skip!();
    let mut frame = front_frame(false);
    frame.wireframe = true;
    let p = draw(&context, &cloud(vec![point([0.0; 3], RED)], 0.4), &frame);
    assert!(near(pixel(&p, 64, 32, 32), RED, 3));
}

#[test]
fn the_cloud_block_binding_of_the_host_is_given_back() {
    let context = context_or_skip!();
    let gl = &context.gl;
    let canvas = Canvas::new(gl, 64, 64);
    // SAFETY: the context is current on this thread for the whole test.
    unsafe {
        let mut renderer = GlRenderer::new(context.proc()).expect("renderer");
        let host = gl.create_buffer().unwrap();
        gl.bind_buffer(glow::UNIFORM_BUFFER, Some(host));
        gl.buffer_data_size(glow::UNIFORM_BUFFER, 256, glow::DYNAMIC_DRAW);
        gl.bind_buffer_range(glow::UNIFORM_BUFFER, 2, Some(host), 16, 64);
        let bound = |gl: &glow::Context| {
            (
                gl.get_parameter_indexed_i32(glow::UNIFORM_BUFFER_BINDING, 2),
                gl.get_parameter_indexed_i64(glow::UNIFORM_BUFFER_START, 2),
                gl.get_parameter_indexed_i64(glow::UNIFORM_BUFFER_SIZE, 2),
            )
        };
        let before = bound(gl);
        renderer
            .set_scene(&cloud(vec![point([0.0; 3], RED)], 0.4))
            .expect("upload");
        assert_eq!(bound(gl), before, "the upload moved binding 2");
        renderer
            .draw(&front_frame(false), canvas.id(), 64, 64)
            .expect("draw");
        assert_eq!(bound(gl), before, "the draw moved binding 2");
        gl.delete_buffer(host);
        renderer.delete();
        canvas.delete(gl);
    }
}

#[test]
fn colour_off_gives_clay_to_a_lit_cloud_and_the_ramp_to_a_bare_one() {
    let context = context_or_skip!();
    let mut frame = front_frame(false);
    frame.layers = ModelLayers::ALL.toggled(model3d::ModelLayer::Color);
    // Two points one above the other, no normals: the ramp makes the upper one lighter.
    let mut scene = cloud(
        vec![point([0.0, -0.5, 0.0], RED), point([0.0, 0.5, 0.0], RED)],
        0.3,
    );
    scene.bounds = Bounds::from_points(&scene.points);
    scene.cloud = CloudInfo {
        size: 0.3,
        colors: true,
        ramp: [0.0, 1.0, 0.0, 0.5],
    };
    let p = draw(&context, &scene, &frame);
    let (low, high) = (pixel(&p, 64, 32, 32 - 9), pixel(&p, 64, 32, 32 + 9));
    assert!(high[0] > low[0] + 20, "{low:?} {high:?}");
    assert_eq!(low[0], low[1], "grey, not red: {low:?}");
    // With a normal the colour layer off is the flat clay.
    let lit = |y| Point::new([0.0, y, 0.0], [255, 0, 0, 255], Some([0.0, 0.0, 1.0]));
    let mut scene = cloud(vec![lit(-0.5), lit(0.5)], 0.3);
    scene.bounds = Bounds::from_points(&scene.points);
    let p = draw(&context, &scene, &frame);
    let (low, high) = (pixel(&p, 64, 32, 32 - 9), pixel(&p, 64, 32, 32 + 9));
    assert_eq!(low, high);
    assert_eq!(low[0], low[1]);
}

/// A binary PLY of a flat sheet of `width` x `rows` points, in scan order, spacing 0.001.
fn sheet_ply(width: usize, rows: usize) -> Vec<u8> {
    let mut bytes = format!(
        "ply\nformat binary_little_endian 1.0\nelement vertex {}\nproperty float x\nproperty float y\nproperty float z\nend_header\n",
        width * rows
    )
    .into_bytes();
    for i in 0..width * rows {
        for c in [(i % width) as f32 * 1e-3, (i / width) as f32 * 1e-3, 0.0] {
            bytes.extend_from_slice(&c.to_le_bytes());
        }
    }
    bytes
}

#[test]
fn a_surface_drawn_at_sixty_percent_has_no_holes_seen_from_an_oblique_angle() {
    let context = context_or_skip!();
    let gl = &context.gl;
    let (w, h) = (512u32, 512u32);
    let scene = model3d::load_bytes(&sheet_ply(1100, 1100), ModelFormat::Ply, None).unwrap();
    let total = scene.points.len();
    let canvas = Canvas::new(gl, w, h);
    // SAFETY: the context is current on this thread for the whole test.
    unsafe {
        let mut renderer = GlRenderer::new(context.proc()).expect("renderer");
        renderer.set_scene(&scene).expect("upload");
        // The sheet is 1.1 wide; the eye is low and to the side of its middle.
        let eye = [0.55, -0.9, 0.7];
        let frame = |budget| ModelFrame {
            view: look_at(
                Vec3::from_f32(eye),
                Vec3::new(0.55, 0.55, 0.0),
                Vec3::new(0.0, 0.0, 1.0),
            ),
            projection: perspective(1.0, 1.0, 0.1, 20.0, DepthRange::MinusOneToOne),
            eye,
            light: [0.0, 0.0, 1.0],
            wireframe: false,
            layers: ModelLayers::ALL,
            point_budget: budget,
        };
        let mut read = |budget| {
            renderer
                .draw(&frame(budget), canvas.id(), w, h)
                .expect("draw");
            canvas.read(gl)
        };
        let all = read(usize::MAX);
        let part = read(total * 6 / 10);
        let covered = |pixels: &[u8], i: usize| {
            !near(
                pixels[i * 4..i * 4 + 4].try_into().unwrap(),
                background(),
                1,
            )
        };
        let (mut outline, mut holes) = (0, 0);
        for i in 0..(w * h) as usize {
            if covered(&all, i) {
                outline += 1;
                holes += usize::from(!covered(&part, i));
            }
        }
        assert!(outline > 20_000, "the sheet is in view: {outline} pixels");
        assert!(
            holes * 200 < outline,
            "{holes} of {outline} pixels of the surface are holes at 60%"
        );
        renderer.delete();
        canvas.delete(gl);
    }
}

fn models_dir() -> PathBuf {
    std::env::var_os("LANTERNA_CLOUDS")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../samples/models/points"))
}

fn write_png(path: &Path, pixels: &[u8], width: u32, height: u32) {
    let mut upright = Vec::with_capacity(pixels.len());
    for row in pixels.chunks_exact((width * 4) as usize).rev() {
        upright.extend_from_slice(row);
    }
    let file = std::fs::File::create(path).unwrap();
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&upright)
        .unwrap();
}

/// (peak, current) working set of this process in megabytes.
fn memory_megabytes() -> (f64, f64) {
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        size: u32,
        faults: u32,
        peak_working_set: usize,
        working_set: usize,
        rest: [usize; 6],
    }
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(process: isize, counters: *mut Counters, size: u32) -> i32;
    }
    let mut counters = Counters {
        size: size_of::<Counters>() as u32,
        ..Counters::default()
    };
    // SAFETY: the structure has the layout of PROCESS_MEMORY_COUNTERS and its size is given.
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.size) };
    let mb = |b: usize| b as f64 / 1_048_576.0;
    (mb(counters.peak_working_set), mb(counters.working_set))
}

fn files_of(path: &Path) -> Vec<PathBuf> {
    if path.is_file() {
        return vec![path.to_path_buf()];
    }
    let mut out = Vec::new();
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for p in entries.flatten().map(|e| e.path()) {
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ply")) {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// Loads each cloud, draws it moving and at rest, writes a picture and prints times and memory. Run
/// one file per process for a memory figure that is that cloud's.
#[test]
#[ignore = "writes pictures and prints numbers; needs samples/models/points and LANTERNA_RENDER_OUT"]
fn render_clouds() {
    let Some(out) = std::env::var_os("LANTERNA_RENDER_OUT").map(PathBuf::from) else {
        eprintln!("SKIPPED: set LANTERNA_RENDER_OUT to a folder");
        return;
    };
    let context = context_or_skip!();
    let gl = &context.gl;
    std::fs::create_dir_all(&out).unwrap();
    let (w, h) = (1280u32, 720u32);
    let canvas = Canvas::new(gl, w, h);
    let aspect = f64::from(w) / f64::from(h);
    // SAFETY: the context is current on this thread for the whole test.
    unsafe {
        let mut renderer = GlRenderer::new(context.proc()).expect("renderer");
        eprintln!("GL: {}", gl.get_parameter_string(glow::RENDERER));
        for path in files_of(&models_dir()) {
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            let t = Instant::now();
            let scene = match model3d::load(&path) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("{name:<22} cannot load: {e}");
                    continue;
                }
            };
            let load_ms = t.elapsed().as_secs_f64() * 1e3;
            let (peak_load, _) = memory_megabytes();
            // A one-point cloud first: what it costs is the program, not the buffer.
            let t = Instant::now();
            renderer
                .set_scene(&cloud(vec![point([0.0; 3], RED)], 1.0))
                .expect("upload");
            gl.finish();
            let program_ms = t.elapsed().as_secs_f64() * 1e3;
            let t = Instant::now();
            renderer.set_scene(&scene).expect("upload");
            gl.finish();
            let upload_ms = t.elapsed().as_secs_f64() * 1e3;
            // The program is built once per renderer: the second upload is the buffer alone.
            let t = Instant::now();
            renderer.set_scene(&scene).expect("upload");
            gl.finish();
            let warm_ms = t.elapsed().as_secs_f64() * 1e3;
            let camera = OrbitCamera::new(&scene.bounds, scene.up, aspect);
            let view = camera.view_matrix();
            let frame = ModelFrame {
                view,
                projection: camera.projection_matrix(aspect, DepthRange::MinusOneToOne),
                eye: camera.eye_position(),
                light: [0.3, 0.8, 0.5],
                wireframe: false,
                layers: ModelLayers::ALL,
                point_budget: usize::MAX,
            };
            let t = Instant::now();
            renderer.draw(&frame, canvas.id(), w, h).expect("draw");
            gl.finish();
            let first_ms = t.elapsed().as_secs_f64() * 1e3;
            write_png(&out.join(format!("gl_{name}.png")), &canvas.read(gl), w, h);
            let timed = |renderer: &mut GlRenderer, moving: bool| {
                let point_budget = if moving { MOVING_BUDGET } else { usize::MAX };
                let frame = ModelFrame {
                    point_budget,
                    ..frame
                };
                renderer.draw(&frame, canvas.id(), w, h).expect("draw");
                let t = Instant::now();
                for _ in 0..10 {
                    renderer.draw(&frame, canvas.id(), w, h).expect("draw");
                }
                gl.finish();
                t.elapsed().as_secs_f64() * 1e2
            };
            let moving_ms = timed(&mut renderer, true);
            write_png(
                &out.join(format!("gl_{name}_moving.png")),
                &canvas.read(gl),
                w,
                h,
            );
            let rest_ms = timed(&mut renderer, false);
            let (peak, now) = memory_megabytes();
            eprintln!(
                "{name:<22} {:>9} points  load {load_ms:>8.0} ms  program {program_ms:>5.1} ms  upload {upload_ms:>6.1} ms (again {warm_ms:>6.1})  first \
                 {first_ms:>6.1} ms  moving {moving_ms:>6.2} ms  rest {rest_ms:>6.2} ms  \
                 memory peak at load {peak_load:.0} MB, peak {peak:.0} MB, now {now:.0} MB  (error {:#x})",
                scene.point_count(),
                gl.get_error()
            );
        }
        renderer.delete();
    }
    canvas.delete(gl);
}
