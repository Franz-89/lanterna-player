use std::sync::Arc;

use super::*;
use crate::model3d::math::{Vec3, look_at, perspective};
use crate::model3d::{
    AlphaMode, Bounds, DepthRange, Material, ModelFormat, ModelLayers, Part, Point, Scene, Texture,
    TextureRef, TextureRole, TextureSource, UpAxis, Vertex, Wrap,
};

const SIZE: u32 = 64;

fn scene_of(vertices: Vec<Vertex>, indices: Vec<u32>, materials: Vec<Material>) -> Scene {
    let material = (!materials.is_empty()).then_some(0);
    let textures = materials
        .iter()
        .filter_map(|m| m.base_color_texture)
        .map(|_| Texture {
            source: TextureSource::Embedded {
                bytes: Arc::from(two_colour_png()),
                mime: None,
            },
            wrap_s: Wrap::Clamp,
            wrap_t: Wrap::Clamp,
            role: TextureRole::Color,
        })
        .collect();
    Scene {
        format: ModelFormat::Stl,
        bounds: Bounds::from_vertices(&vertices),
        parts: vec![Part {
            first_index: 0,
            index_count: indices.len() as u32,
            material,
        }],
        vertices,
        indices,
        materials,
        textures,
        up: UpAxis::Y,
        warnings: Vec::new(),
        vertex_colors: false,
        points: Vec::new(),
        cloud: Default::default(),
    }
}

fn vertex(position: [f32; 3], color: [u8; 4]) -> Vertex {
    Vertex {
        position,
        color,
        uv: [(position[0] + 1.0) / 2.0, 0.5],
        ..Vertex::default()
    }
}

fn unlit() -> Material {
    Material {
        unlit: true,
        ..Material::default()
    }
}

fn triangle(points: [[f32; 3]; 3], color: [u8; 4]) -> (Vec<Vertex>, Vec<u32>) {
    (points.map(|p| vertex(p, color)).to_vec(), vec![0, 1, 2])
}

/// A camera 5 units in front of the origin looking down -Z.
fn front() -> ModelFrame {
    let eye = Vec3::new(0.0, 0.0, 5.0);
    let view = look_at(eye, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0));
    ModelFrame {
        view,
        projection: perspective(
            45f64.to_radians(),
            1.0,
            0.5,
            50.0,
            DepthRange::MinusOneToOne,
        ),
        eye: eye.to_f32(),
        light: light_for_view(&view),
        wireframe: false,
        layers: ModelLayers::ALL,
        point_budget: usize::MAX,
    }
}

fn pixel(image: &StillImage, x: u32, y: u32) -> [u8; 3] {
    let at = (y as usize * image.width as usize + x as usize) * 3;
    [image.rgb[at], image.rgb[at + 1], image.rgb[at + 2]]
}

fn is_background(p: [u8; 3]) -> bool {
    p == background_rgb()
}

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

#[test]
fn a_triangle_is_drawn_where_it_is_with_its_apex_up() {
    let (v, i) = triangle([[-1., -1., 0.], [1., -1., 0.], [0., 1., 0.]], RED);
    let scene = scene_of(v, i, vec![unlit()]);
    let image = render_frame(&scene, &front(), SIZE, SIZE);
    // Seen from 5 units with a 45 degree view the triangle spans about rows 16..48.
    assert_eq!(pixel(&image, 32, 40), [255, 0, 0]);
    assert!(is_background(pixel(&image, 3, 3)));
    // The apex is above the base: narrow at the top, wide at the bottom.
    assert!(!is_background(pixel(&image, 32, 20)));
    assert!(is_background(pixel(&image, 22, 20)));
    assert!(!is_background(pixel(&image, 22, 44)));
    assert!(is_background(pixel(&image, 32, 54)));
}

#[test]
fn the_nearer_surface_wins_whatever_the_order() {
    let near = [[-1., -1., 1.], [1., -1., 1.], [0., 1., 1.]];
    let far = [[-1., -1., 0.], [1., -1., 0.], [0., 1., 0.]];
    let draw = |first: ([[f32; 3]; 3], [u8; 4]), second: ([[f32; 3]; 3], [u8; 4])| {
        let (mut v, mut i) = triangle(first.0, first.1);
        let (v2, _) = triangle(second.0, second.1);
        v.extend(v2);
        i.extend([3, 4, 5]);
        render_frame(&scene_of(v, i, vec![unlit()]), &front(), SIZE, SIZE)
    };
    let a = draw((near, RED), (far, BLUE));
    let b = draw((far, BLUE), (near, RED));
    assert_eq!(a, b);
    // The far one is bigger on screen only by its distance: the middle is the near, red one.
    assert_eq!(pixel(&a, 32, 40), [255, 0, 0]);
}

#[test]
fn both_sides_are_drawn_and_lit_alike() {
    let lit = |points: [[f32; 3]; 3]| {
        let (v, i) = triangle(points, [255; 4]);
        render_frame(&scene_of(v, i, vec![]), &front(), SIZE, SIZE)
    };
    let a = lit([[-1., -1., 0.], [1., -1., 0.], [0., 1., 0.]]);
    // The same triangle wound the other way (its back faces the camera).
    let b = lit([[1., -1., 0.], [-1., -1., 0.], [0., 1., 0.]]);
    assert!(!is_background(pixel(&a, 32, 40)));
    assert_eq!(a, b);
}

#[test]
fn a_masked_material_drops_what_is_below_its_cutoff() {
    let masked = |alpha: f32| {
        let (v, i) = triangle([[-1., -1., 0.], [1., -1., 0.], [0., 1., 0.]], RED);
        let material = Material {
            unlit: true,
            alpha: AlphaMode::Mask(0.5),
            base_color: [1.0, 1.0, 1.0, alpha],
            ..Material::default()
        };
        render_frame(&scene_of(v, i, vec![material]), &front(), SIZE, SIZE)
    };
    assert!(is_background(pixel(&masked(0.2), 32, 40)));
    assert_eq!(pixel(&masked(0.8), 32, 40), [255, 0, 0]);
}

#[test]
fn a_blended_part_mixes_with_what_is_behind_it() {
    let (v, i) = triangle([[-1., -1., 0.], [1., -1., 0.], [0., 1., 0.]], RED);
    let material = Material {
        unlit: true,
        alpha: AlphaMode::Blend,
        base_color: [1.0, 1.0, 1.0, 0.5],
        ..Material::default()
    };
    let image = render_frame(&scene_of(v, i, vec![material]), &front(), SIZE, SIZE);
    let p = pixel(&image, 32, 40);
    let bg = background_rgb();
    // Half red over the dark background: red about 128 + half the background's.
    assert!((120..=145).contains(&p[0]), "{p:?}");
    assert!(p[1] <= bg[1], "{p:?}");
    assert!(p[2] <= bg[2] + 1, "{p:?}");
}

/// A cube of side 2 centred at `centre`, all vertices of one colour, unlit.
fn cube_at(centre: [f32; 3], color: [u8; 4], vertices: &mut Vec<Vertex>, indices: &mut Vec<u32>) {
    for t in crate::model3d::testing::cube() {
        for corner in t {
            indices.push(vertices.len() as u32);
            vertices.push(vertex(
                [
                    centre[0] + corner[0] * 0.5,
                    centre[1] + corner[1] * 0.5,
                    centre[2] + corner[2] * 0.5,
                ],
                color,
            ));
        }
    }
}

/// The rows of the mean of the pixels that satisfy `pick`.
fn mean_row(image: &StillImage, pick: impl Fn([u8; 3]) -> bool) -> f64 {
    let (mut sum, mut count) = (0.0, 0.0);
    for y in 0..image.height {
        for x in 0..image.width {
            if pick(pixel(image, x, y)) {
                sum += f64::from(y);
                count += 1.0;
            }
        }
    }
    assert!(count > 0.0, "no pixel picked");
    sum / count
}

#[test]
fn the_up_axis_of_the_file_is_up_in_the_picture() {
    for (up, axis) in [(UpAxis::Y, 1), (UpAxis::Z, 2)] {
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        let mut high = [0.0; 3];
        high[axis] = 3.0;
        let mut low = [0.0; 3];
        low[axis] = -3.0;
        cube_at(high, RED, &mut vertices, &mut indices);
        cube_at(low, BLUE, &mut vertices, &mut indices);
        let mut scene = scene_of(vertices, indices, vec![unlit()]);
        scene.up = up;
        let image = render_still(&scene, 96, 96);
        let red = mean_row(&image, |p| p[0] > 200 && p[2] < 60);
        let blue = mean_row(&image, |p| p[2] > 200 && p[0] < 60);
        assert!(red < blue, "{up:?}: red at {red}, blue at {blue}");
    }
}

#[test]
fn the_picture_does_not_depend_on_the_thread_count() {
    let (positions, indices) = crate::model3d::testing::sphere(48, 64);
    let vertices: Vec<Vertex> = positions
        .iter()
        .map(|&p| Vertex {
            position: p,
            normal: p,
            ..Vertex::default()
        })
        .collect();
    let scene = scene_of(vertices, indices, Vec::new());
    let render = |threads: usize| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| render_still(&scene, 160, 90))
    };
    let one = render(1);
    assert_eq!(one, render(2));
    assert_eq!(one, render(7));
    assert!(!is_background(pixel(&one, 80, 45)));
}

#[test]
fn a_sphere_is_shaded_not_flat() {
    let (positions, indices) = crate::model3d::testing::sphere(32, 48);
    let vertices: Vec<Vertex> = positions
        .iter()
        .map(|&p| Vertex {
            position: p,
            normal: p,
            ..Vertex::default()
        })
        .collect();
    let image = render_still(&scene_of(vertices, indices, Vec::new()), 96, 96);
    let lit: Vec<u32> = (0..image.height)
        .flat_map(|y| (0..image.width).map(move |x| (x, y)))
        .map(|(x, y)| pixel(&image, x, y))
        .filter(|p| !is_background(*p))
        .map(|p| u32::from(p[0]))
        .collect();
    assert!(lit.len() > 1500);
    assert!(lit.iter().max().unwrap() - lit.iter().min().unwrap() > 60);
}

fn two_colour_png() -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, 2, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&[255, 0, 0, 255, 0, 0, 255, 255])
        .unwrap();
    out
}

#[test]
fn the_base_colour_texture_is_read_with_its_uv() {
    // A square from x = -1 to 1 whose u runs 0..1 across it.
    let corners = [[-1., -1., 0.], [1., -1., 0.], [1., 1., 0.], [-1., 1., 0.]];
    let vertices: Vec<Vertex> = corners.map(|p| vertex(p, [255; 4])).to_vec();
    let material = Material {
        unlit: true,
        base_color_texture: Some(TextureRef {
            texture: 0,
            transform: None,
        }),
        ..Material::default()
    };
    let image = render_frame(
        &scene_of(vertices, vec![0, 1, 2, 0, 2, 3], vec![material]),
        &front(),
        SIZE,
        SIZE,
    );
    let left = pixel(&image, 24, 32);
    let right = pixel(&image, 40, 32);
    assert!(left[0] > 200 && left[2] < 60, "{left:?}");
    assert!(right[2] > 200 && right[0] < 60, "{right:?}");
}

#[test]
fn hostile_scenes_give_a_picture_and_do_not_panic() {
    let nan = f32::NAN;
    let inf = f32::INFINITY;
    let points = [
        [nan, 0., 0.],
        [inf, 1., 0.],
        [-inf, -1., 1.],
        [1e30, 1e30, 1e30],
        [-1e30, 5., -1e30],
        [0., 0., 0.],
        [1., 0., 0.],
        [0., 1., 0.],
        [3e38, 3e38, 3e38],
        [-3e38, 0., 0.],
    ];
    let vertices: Vec<Vertex> = points.map(|p| vertex(p, [255; 4])).to_vec();
    // Every triple of vertices, plus indices past the end and a lone index.
    let mut indices: Vec<u32> = Vec::new();
    for a in 0..10u32 {
        for b in 0..10u32 {
            for c in 0..10u32 {
                indices.extend([a, b, c]);
            }
        }
    }
    indices.extend([0, 99, 3, 1, 4_000_000_000, 2, 7]);
    let scene = scene_of(vertices, indices, vec![]);
    let image = render_still(&scene, 80, 45);
    assert_eq!((image.width, image.height), (80, 45));
    // And the same through a camera inside the geometry (everything crosses the near plane).
    let inside = ModelFrame {
        eye: [0.2, 0.2, 0.2],
        ..front()
    };
    let _ = render_frame(&scene, &inside, 80, 45);
}

#[test]
fn an_empty_or_degenerate_scene_is_the_background() {
    let scene = scene_of(Vec::new(), Vec::new(), Vec::new());
    let image = render_still(&scene, 32, 18);
    assert!((0..18).all(|y| (0..32).all(|x| is_background(pixel(&image, x, y)))));
    // Sizes are clamped, not trusted.
    let image = render_still(&scene, 0, 5_000_000);
    assert_eq!((image.width, image.height), (1, MAX_SIDE));
}

#[test]
fn a_triangle_across_the_near_plane_is_cut_not_dropped() {
    // A floor through the eye: the near part is cut off, the far part still shows.
    let floor = [[-100., -1., 100.], [100., -1., 100.], [0., -1., -100.]];
    let (v, i) = triangle(floor, RED);
    let scene = scene_of(v, i, vec![unlit()]);
    let image = render_frame(&scene, &front(), SIZE, SIZE);
    assert_eq!(pixel(&image, 32, 56), [255, 0, 0]);
    assert!(is_background(pixel(&image, 32, 4)));
}

#[test]
fn a_flood_of_big_triangles_ends_in_bounded_time() {
    let (positions, _) = triangle([[-3., -3., 0.], [3., -3., 0.], [0., 3., 0.]], RED);
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for k in 0..40_000u32 {
        let z = (k % 7) as f32 * 0.01;
        for v in &positions {
            let mut v = *v;
            v.position[2] = -z;
            indices.push(vertices.len() as u32);
            vertices.push(v);
        }
    }
    let scene = scene_of(vertices, indices, vec![unlit()]);
    let began = std::time::Instant::now();
    let image = render_frame(&scene, &front(), 160, 90);
    assert_eq!(image.rgb.len(), 160 * 90 * 3);
    assert!(began.elapsed().as_secs() < 30, "{:?}", began.elapsed());
}

#[test]
fn the_lighting_numbers_are_the_shaders() {
    // `shade.rs` copies these lines of the shader: when one changes there, change the Rust too and this list.
    let wgsl = include_str!("../../../shaders/model.wgsl");
    for line in shade::MIRRORED {
        assert!(
            wgsl.contains(line),
            "model.wgsl no longer contains `{line}`: update still/shade.rs"
        );
    }
}

#[test]
fn the_jpeg_of_a_picture_decodes_to_its_size() {
    let (v, i) = triangle([[-1., -1., 0.], [1., -1., 0.], [0., 1., 0.]], RED);
    let image = render_frame(&scene_of(v, i, vec![unlit()]), &front(), 48, 27);
    let jpeg = image.encode_jpeg(80).unwrap();
    assert_eq!(&jpeg[..3], &[0xFF, 0xD8, 0xFF]);
    let decoder = ::image::codecs::jpeg::JpegDecoder::new(std::io::Cursor::new(&jpeg)).unwrap();
    use ::image::ImageDecoder;
    assert_eq!(decoder.dimensions(), (48, 27));
}

#[test]
fn many_textures_keep_the_same_memory_as_a_few() {
    let kept =
        |count: usize| count * texels::side_for(count) as usize * texels::side_for(count) as usize;
    assert_eq!(texels::side_for(1), texels::MAX_SIDE);
    assert_eq!(texels::side_for(64), texels::MAX_SIDE);
    for count in [65, 100, 256] {
        assert!(kept(count) <= 64 * 512 * 512, "{count}");
        assert!(texels::side_for(count) >= 8);
    }
    assert_eq!(texels::side_for(0), texels::MAX_SIDE);
}

fn cloud_of(points: Vec<Point>, size: f32) -> Scene {
    let mut scene = scene_of(Vec::new(), Vec::new(), Vec::new());
    scene.parts.clear();
    scene.points = points;
    scene.cloud = crate::model3d::CloudInfo {
        size,
        colors: true,
        ..Default::default()
    };
    scene
}

#[test]
fn a_cloud_is_drawn_where_its_points_are_and_the_nearer_point_wins() {
    let at = |x: f32, z: f32, c: [u8; 4]| Point::new([x, 0.0, z], c, None);
    // 0.4 units at 5 units away with a 45 degree view: about 10 pixels in 64.
    let image = render_frame(
        &cloud_of(vec![at(-1.0, 0.0, RED), at(1.0, 0.0, BLUE)], 0.4),
        &front(),
        SIZE,
        SIZE,
    );
    assert!(!is_background(pixel(&image, 32 - 16, 32)));
    assert!(is_background(pixel(&image, 32, 32)));
    assert!(pixel(&image, 32 - 16, 32)[0] > 200 && pixel(&image, 32 + 16, 32)[2] > 200);
    let both =
        |first, second| render_frame(&cloud_of(vec![first, second], 0.4), &front(), SIZE, SIZE);
    let (near, far) = (at(0.0, 1.0, RED), at(0.0, -1.0, BLUE));
    let (a, b) = (both(near, far), both(far, near));
    assert_eq!(a, b);
    assert!(pixel(&a, 32, 32)[0] > 200 && pixel(&a, 32, 32)[2] < 60);
}

#[test]
fn points_hide_behind_a_triangle_in_front_of_them() {
    let (v, i) = triangle([[-3., -3., 1.], [3., -3., 1.], [0., 3., 1.]], BLUE);
    let mut scene = scene_of(v, i, vec![unlit()]);
    scene.points = vec![
        Point::new([0.0, 0.0, 0.0], RED, None),
        Point::new([0.0, 0.0, 2.0], RED, None),
    ];
    scene.cloud = crate::model3d::CloudInfo {
        size: 0.3,
        colors: true,
        ..Default::default()
    };
    let image = render_frame(&scene, &front(), SIZE, SIZE);
    // The point at z = 2 is in front of the triangle at z = 1, the one at z = 0 is behind it.
    assert_eq!(pixel(&image, 32, 32)[0], 255);
    scene.points.remove(1);
    let image = render_frame(&scene, &front(), SIZE, SIZE);
    assert_eq!(pixel(&image, 32, 32), [0, 0, 255]);
}

#[test]
fn colour_off_ramps_a_cloud_without_normals_and_makes_clay_of_a_lit_one() {
    use crate::model3d::{ModelLayer, ModelLayers};
    let frame = ModelFrame {
        layers: ModelLayers::ALL.toggled(ModelLayer::Color),
        ..front()
    };
    let at = |y: f32, normal| Point::new([0.0, y, 0.0], RED, normal);
    let mut scene = cloud_of(vec![at(-1.0, None), at(1.0, None)], 0.6);
    scene.cloud.ramp = [0.0, 0.5, 0.0, 0.5];
    let image = render_frame(&scene, &frame, SIZE, SIZE);
    let (high, low) = (pixel(&image, 32, 32 - 14), pixel(&image, 32, 32 + 14));
    assert!(high[0] > low[0] + 20, "{low:?} {high:?}");
    assert_eq!(low[0], low[1], "grey, not red");
    let normal = Some([0.0, 0.0, 1.0]);
    let lit = cloud_of(vec![at(-1.0, normal), at(1.0, normal)], 0.6);
    let image = render_frame(&lit, &frame, SIZE, SIZE);
    let (a, b) = (pixel(&image, 32, 32 - 14), pixel(&image, 32, 32 + 14));
    assert!(a[0].abs_diff(b[0]) <= 3 && a[0] == a[1], "{a:?} {b:?}");
}
