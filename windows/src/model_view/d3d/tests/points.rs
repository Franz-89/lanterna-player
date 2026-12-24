//! The points of a cloud: where they land, which one wins, what a prefix draws.

use super::*;
use lanterna_core::model3d::{CloudInfo, MOVING_BUDGET, Point};

/// A scene of only points; the clip-space frame of the other tests sees them as they are given.
fn cloud(points: Vec<Point>, size: f32) -> Scene {
    let mut s = scene(vec![], vec![], vec![]);
    s.points = points;
    s.cloud = CloudInfo {
        size,
        colors: true,
        ..CloudInfo::default()
    };
    s
}

fn red(x: f32, y: f32, z: f32) -> Point {
    Point::new([x, y, z], [255, 0, 0, 255], None)
}

fn green(x: f32, y: f32, z: f32) -> Point {
    Point::new([x, y, z], [0, 255, 0, 255], None)
}

/// The pixels that are not the background.
fn painted(p: &Picture) -> Vec<(u32, u32)> {
    (0..p.height)
        .flat_map(|y| (0..p.width).map(move |x| (x, y)))
        .filter(|&(x, y)| !near(p.rgb(x, y), background(), 4))
        .collect()
}

#[test]
fn a_point_lands_where_it_should_with_its_colour() {
    let mut r = renderer();
    // Clip (-0.5, 0.5) is the upper left quarter; 0.2 world units are 6 pixels in a 64 picture.
    let p = draw(
        &mut r,
        &cloud(vec![red(-0.5, 0.5, 0.5)], 0.2),
        &clip_frame(),
    );
    assert!(
        near(p.rgb(W / 4, H / 4), RED, 3),
        "{:?}",
        p.rgb(W / 4, H / 4)
    );
    assert!(near(p.rgb(3 * W / 4, 3 * H / 4), background(), 1));
    let dots = painted(&p);
    assert!(
        dots.iter()
            .all(|&(x, y)| x.abs_diff(W / 4) <= 5 && y.abs_diff(H / 4) <= 5),
        "{dots:?}"
    );
}

#[test]
fn a_tiny_point_still_shows_and_a_huge_one_is_limited() {
    let mut r = renderer();
    let p = draw(
        &mut r,
        &cloud(vec![red(0.0, 0.0, 0.5)], 1.0e-6),
        &clip_frame(),
    );
    assert!(!painted(&p).is_empty(), "a point of no size vanished");
    let p = draw(
        &mut r,
        &cloud(vec![red(0.0, 0.0, 0.5)], 100.0),
        &clip_frame(),
    );
    assert!(
        painted(&p).len() < (W * H / 2) as usize,
        "{}",
        painted(&p).len()
    );
}

#[test]
fn the_nearer_point_wins_whatever_the_order() {
    for red_first in [true, false] {
        let mut r = renderer();
        let (near_red, far_green) = (red(0.0, 0.0, 0.3), green(0.0, 0.0, 0.7));
        let points = if red_first {
            vec![near_red, far_green]
        } else {
            vec![far_green, near_red]
        };
        let p = draw(&mut r, &cloud(points, 0.3), &clip_frame());
        assert!(
            near(p.rgb(W / 2, H / 2), RED, 3),
            "{:?}",
            p.rgb(W / 2, H / 2)
        );
    }
}

#[test]
fn points_and_triangles_share_the_depth() {
    let mut r = renderer();
    let mut s = scene(
        vec![
            vertex(-1.0, -1.0, 0.5, [0.0; 2]),
            vertex(3.0, -1.0, 0.5, [0.0; 2]),
            vertex(-1.0, 3.0, 0.5, [0.0; 2]),
        ],
        vec![Part {
            first_index: 0,
            index_count: 3,
            material: Some(0),
        }],
        vec![unlit([0.0, 0.0, 1.0])],
    );
    // One point in front of the triangle, one behind it.
    s.points = vec![red(-0.5, 0.0, 0.2), green(0.5, 0.0, 0.8)];
    s.cloud = CloudInfo {
        size: 0.2,
        colors: true,
        ..CloudInfo::default()
    };
    let p = draw(&mut r, &s, &clip_frame());
    assert!(
        near(p.rgb(W / 4, H / 2), RED, 3),
        "{:?}",
        p.rgb(W / 4, H / 2)
    );
    assert!(
        near(p.rgb(3 * W / 4, H / 2), [0, 0, 255], 3),
        "{:?}",
        p.rgb(3 * W / 4, H / 2)
    );
}

#[test]
fn a_moving_view_draws_a_prefix_and_the_rest_comes_at_rest() {
    let n = 2 * MOVING_BUDGET + 4;
    // The first MOVING_BUDGET points are red and in the left half; the others are green, right.
    let points: Vec<Point> = (0..n)
        .map(|i| {
            if i < MOVING_BUDGET {
                red(-0.5, 0.0, 0.5)
            } else {
                green(0.5, 0.0, 0.5)
            }
        })
        .collect();
    let mut r = renderer();
    r.set_scene(&cloud(points, 0.2)).expect("upload");
    let mut frame = clip_frame();
    frame.point_budget = MOVING_BUDGET;
    let moving = draw_loaded(&mut r, &frame, W, H);
    assert!(near(moving.rgb(W / 4, H / 2), RED, 3));
    assert!(near(moving.rgb(3 * W / 4, H / 2), background(), 1));
    frame.point_budget = usize::MAX;
    let rest = draw_loaded(&mut r, &frame, W, H);
    assert!(near(rest.rgb(3 * W / 4, H / 2), GREEN, 3));
}

#[test]
fn a_cloud_bigger_than_one_buffer_draws_across_the_buffers() {
    // One buffer holds 4M points: the last ones are in a second buffer.
    let first = 4 << 20;
    let points: Vec<Point> = (0..first + 1000)
        .map(|i| {
            if i < first {
                red(-0.5, 0.0, 0.5)
            } else {
                green(0.5, 0.0, 0.5)
            }
        })
        .collect();
    let mut r = renderer();
    r.set_scene(&cloud(points, 0.2)).expect("upload");
    let mut frame = clip_frame();
    frame.point_budget = MOVING_BUDGET;
    let part = draw_loaded(&mut r, &frame, W, H);
    assert!(near(part.rgb(3 * W / 4, H / 2), background(), 1));
    frame.point_budget = first + 10;
    let across = draw_loaded(&mut r, &frame, W, H);
    assert!(near(across.rgb(3 * W / 4, H / 2), GREEN, 3));
    frame.point_budget = usize::MAX;
    let all = draw_loaded(&mut r, &frame, W, H);
    assert!(near(all.rgb(W / 4, H / 2), RED, 3));
    assert!(near(all.rgb(3 * W / 4, H / 2), GREEN, 3));
}

#[test]
fn colour_off_shows_the_ramp_of_a_cloud_without_normals_and_clay_with_them() {
    let mut r = renderer();
    let mut frame = clip_frame();
    frame.layers =
        lanterna_core::model3d::ModelLayers::ALL.toggled(lanterna_core::model3d::ModelLayer::Color);
    let mut s = cloud(vec![red(0.0, -0.5, 0.5), red(0.0, 0.5, 0.5)], 0.2);
    s.cloud.ramp = [0.0, 1.0, 0.0, 0.5];
    let p = draw(&mut r, &s, &frame);
    let (high, low) = (p.rgb(W / 2, H / 4), p.rgb(W / 2, 3 * H / 4));
    assert!(
        i32::from(high[0]) > i32::from(low[0]) + 20,
        "{low:?} {high:?}"
    );
    assert_eq!(low[0], low[1], "grey, not red");
    let lit = |y| Point::new([0.0, y, 0.5], [255, 0, 0, 255], Some([0.0, 0.0, 1.0]));
    let p = draw(&mut r, &cloud(vec![lit(-0.5), lit(0.5)], 0.2), &frame);
    let (top, bottom) = (p.rgb(W / 2, H / 4), p.rgb(W / 2, 3 * H / 4));
    assert!(near(top, bottom, 3));
    assert_eq!(top[0], top[1], "clay is grey");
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

/// Loads the clouds of `LANTERNA_CLOUDS` (a file or a folder, default `samples/models/points`) on the
/// GPU, writes `d3d_<name>.png` and `d3d_<name>_moving.png` into `LANTERNA_RENDER_OUT` and prints the
/// upload, first frame, moving and rest frame times. Run it with `--release`.
#[test]
#[ignore = "writes pictures and prints numbers; needs samples/models/points and LANTERNA_RENDER_OUT"]
fn render_clouds() {
    use lanterna_core::model3d::{self, DepthRange, ModelLayers, OrbitCamera};
    use std::time::Instant;
    let Some(out) = std::env::var_os("LANTERNA_RENDER_OUT").map(std::path::PathBuf::from) else {
        eprintln!("SKIPPED: set LANTERNA_RENDER_OUT to a folder");
        return;
    };
    let source = std::env::var_os("LANTERNA_CLOUDS").map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../samples/models/points"),
        std::path::PathBuf::from,
    );
    let mut files = Vec::new();
    let mut stack = vec![source];
    while let Some(path) = stack.pop() {
        if path.is_dir() {
            stack.extend(
                std::fs::read_dir(&path)
                    .unwrap()
                    .flatten()
                    .map(|e| e.path()),
            );
        } else if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("ply"))
        {
            files.push(path);
        }
    }
    files.sort();
    std::fs::create_dir_all(&out).unwrap();
    let mut r = D3dRenderer::new(Adapter::Default).expect("a renderer");
    let (w, h) = (1280, 720);
    let aspect = f64::from(w) / f64::from(h);
    for path in files {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let scene = match model3d::load(&path) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("{name:<22} cannot load: {e}");
                continue;
            }
        };
        let t = Instant::now();
        r.set_scene(&scene).expect("upload");
        let upload_ms = t.elapsed().as_secs_f64() * 1e3;
        let camera = OrbitCamera::new(&scene.bounds, scene.up, aspect);
        let frame = ModelFrame {
            view: camera.view_matrix(),
            projection: camera.projection_matrix(aspect, DepthRange::ZeroToOne),
            eye: camera.eye_position(),
            light: [0.3, 0.8, 0.5],
            wireframe: false,
            point_budget: usize::MAX,
            layers: ModelLayers::ALL,
        };
        let target = offscreen(&r, w, h);
        let timed = |r: &mut D3dRenderer, moving: bool| {
            let point_budget = if moving { MOVING_BUDGET } else { usize::MAX };
            let frame = ModelFrame {
                point_budget,
                ..frame
            };
            r.draw(&frame, &target).expect("draw");
            let t = Instant::now();
            for _ in 0..10 {
                r.draw(&frame, &target).expect("draw");
            }
            // The readback waits for the queued work.
            let picture = read_back(r, &target);
            (t.elapsed().as_secs_f64() * 1e2, picture)
        };
        let t = Instant::now();
        r.draw(&frame, &target).expect("draw");
        let first = read_back(&r, &target);
        let first_ms = t.elapsed().as_secs_f64() * 1e3;
        write_png(&out.join(format!("d3d_{name}.png")), &first);
        let (moving_ms, moving) = timed(&mut r, true);
        write_png(&out.join(format!("d3d_{name}_moving.png")), &moving);
        let (rest_ms, _) = timed(&mut r, false);
        let (peak, now) = memory_megabytes();
        eprintln!(
            "{name:<22} {:>9} points  upload {upload_ms:>6.1} ms  first {first_ms:>6.1} ms  moving {moving_ms:>6.2} ms  rest {rest_ms:>6.2} ms  memory peak {peak:.0} MB now {now:.0} MB",
            scene.points.len()
        );
    }
}

fn write_png(path: &std::path::Path, picture: &Picture) {
    let file = std::fs::File::create(path).unwrap();
    let mut encoder =
        png::Encoder::new(std::io::BufWriter::new(file), picture.width, picture.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&picture.rgba)
        .unwrap();
}
