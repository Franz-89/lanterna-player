//! Headless tests of the renderer: a WARP device draws into an offscreen texture that is read back,
//! so they run on a machine without a GPU (CI).

use super::*;
use lanterna_core::model3d::math::IDENTITY;
use lanterna_core::model3d::{
    AlphaMode, Bounds, DepthRange, Material, ModelFormat, Part, TextureRef, TextureSource, UpAxis,
    Vertex, Wrap,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};

mod layers;
mod points;

const W: u32 = 64;
const H: u32 = 64;

/// A picture read back: `rgb(x, y)` with the origin at the top left.
struct Picture {
    width: u32,
    height: u32,
    /// RGBA, rows top to bottom.
    rgba: Vec<u8>,
}

impl Picture {
    fn rgb(&self, x: u32, y: u32) -> [u8; 3] {
        let i = ((y * self.width + x) * 4) as usize;
        [self.rgba[i], self.rgba[i + 1], self.rgba[i + 2]]
    }
}

fn near(a: [u8; 3], b: [u8; 3], tolerance: i32) -> bool {
    a.iter()
        .zip(b)
        .all(|(&a, b)| (i32::from(a) - i32::from(b)).abs() <= tolerance)
}

fn background() -> [u8; 3] {
    BACKGROUND.map(|c| (c * 255.0).round() as u8)
}

fn offscreen(renderer: &D3dRenderer, width: u32, height: u32) -> ID3D11Texture2D {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
        ..Default::default()
    };
    let mut texture = None;
    // SAFETY: descriptor and out pointer live through the call.
    unsafe {
        renderer
            .device()
            .CreateTexture2D(&desc, None, Some(&mut texture))
            .expect("offscreen texture");
    }
    texture.expect("a texture")
}

fn read_back(renderer: &D3dRenderer, texture: &ID3D11Texture2D) -> Picture {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    // SAFETY: plain query.
    unsafe { texture.GetDesc(&mut desc) };
    let staging_desc = D3D11_TEXTURE2D_DESC {
        Usage: D3D11_USAGE_STAGING,
        BindFlags: 0,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        MiscFlags: 0,
        ..desc
    };
    let mut staging = None;
    // SAFETY: the staging texture is ours, mapped for reading after the copy.
    unsafe {
        renderer
            .device()
            .CreateTexture2D(&staging_desc, None, Some(&mut staging))
            .expect("staging texture");
        let staging = staging.expect("a texture");
        renderer.context().CopyResource(&staging, texture);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        renderer
            .context()
            .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
            .expect("map");
        let mut rgba = Vec::with_capacity((desc.Width * desc.Height * 4) as usize);
        for y in 0..desc.Height {
            let row = std::slice::from_raw_parts(
                mapped
                    .pData
                    .cast::<u8>()
                    .add((y * mapped.RowPitch) as usize),
                (desc.Width * 4) as usize,
            );
            for px in row.as_chunks::<4>().0 {
                rgba.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
            }
        }
        renderer.context().Unmap(&staging, 0);
        Picture {
            width: desc.Width,
            height: desc.Height,
            rgba,
        }
    }
}

fn renderer() -> D3dRenderer {
    D3dRenderer::new(Adapter::Warp).expect("a WARP renderer")
}

/// The vertices are given in clip space: identity camera, depth 0..1.
fn clip_frame() -> ModelFrame {
    ModelFrame {
        view: IDENTITY,
        projection: IDENTITY,
        eye: [0.0, 0.0, 5.0],
        light: [0.0, 0.0, 1.0],
        wireframe: false,
        point_budget: usize::MAX,
        layers: lanterna_core::model3d::ModelLayers::ALL,
    }
}

fn vertex(x: f32, y: f32, z: f32, uv: [f32; 2]) -> Vertex {
    Vertex {
        position: [x, y, z],
        normal: [0.0, 0.0, 1.0],
        uv,
        color: [255; 4],
    }
}

/// A flat colour that the light cannot change: linear `base_color`, unlit.
fn unlit(rgb: [f32; 3]) -> Material {
    Material {
        base_color: [rgb[0], rgb[1], rgb[2], 1.0],
        unlit: true,
        ..Material::default()
    }
}

fn scene(vertices: Vec<Vertex>, parts: Vec<Part>, materials: Vec<Material>) -> Scene {
    let indices = (0..vertices.len() as u32).collect();
    Scene {
        format: ModelFormat::Stl,
        vertices,
        indices,
        parts,
        materials,
        textures: vec![],
        bounds: Bounds::default(),
        up: UpAxis::Y,
        warnings: vec![],
        vertex_colors: false,
        points: Vec::new(),
        cloud: Default::default(),
    }
}

fn draw(renderer: &mut D3dRenderer, scene: &Scene, frame: &ModelFrame) -> Picture {
    renderer.set_scene(scene).expect("upload");
    draw_loaded(renderer, frame, W, H)
}

fn draw_loaded(renderer: &mut D3dRenderer, frame: &ModelFrame, w: u32, h: u32) -> Picture {
    let target = offscreen(renderer, w, h);
    renderer.draw(frame, &target).expect("draw");
    read_back(renderer, &target)
}

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];

#[test]
fn an_empty_renderer_draws_the_background() {
    let mut r = renderer();
    let p = draw_loaded(&mut r, &clip_frame(), W, H);
    for (x, y) in [(0, 0), (W / 2, H / 2), (W - 1, H - 1)] {
        assert!(near(p.rgb(x, y), background(), 1), "{:?}", p.rgb(x, y));
    }
}

#[test]
fn a_triangle_lands_where_it_should_and_the_edge_is_antialiased() {
    let mut r = renderer();
    // The lower-left half of the picture: clip y is up, the picture's first row is the top.
    let s = scene(
        vec![
            vertex(-0.8, -0.8, 0.5, [0.0; 2]),
            vertex(0.8, -0.8, 0.5, [0.0; 2]),
            vertex(-0.8, 0.8, 0.5, [0.0; 2]),
        ],
        vec![Part {
            first_index: 0,
            index_count: 3,
            material: Some(0),
        }],
        vec![unlit([1.0, 0.0, 0.0])],
    );
    let p = draw(&mut r, &s, &clip_frame());
    // Inside, near the right angle (lower left of the picture).
    assert!(
        near(p.rgb(W / 4, 3 * H / 4), RED, 2),
        "{:?}",
        p.rgb(W / 4, 3 * H / 4)
    );
    // The opposite corner is outside.
    assert!(near(p.rgb(3 * W / 4, H / 4), background(), 1));
    assert!(near(p.rgb(W - 1, 0), background(), 1));
    // Along the diagonal edge some pixel is neither red nor background: multisampling.
    let mixed = (0..H).any(|y| {
        (0..W).any(|x| {
            let c = p.rgb(x, y);
            !near(c, RED, 8) && !near(c, background(), 8)
        })
    });
    assert!(mixed, "no antialiased pixel");
}

#[test]
fn the_nearer_triangle_wins_whatever_the_drawing_order() {
    let quad = |z: f32, x0: f32| {
        vec![
            vertex(x0, -0.6, z, [0.0; 2]),
            vertex(x0 + 1.0, -0.6, z, [0.0; 2]),
            vertex(x0, 0.6, z, [0.0; 2]),
            vertex(x0 + 1.0, -0.6, z, [0.0; 2]),
            vertex(x0 + 1.0, 0.6, z, [0.0; 2]),
            vertex(x0, 0.6, z, [0.0; 2]),
        ]
    };
    for red_first in [true, false] {
        let mut r = renderer();
        // Red is the near quad (z = 0.3) on the left, green the far one (z = 0.7) on the right;
        // they overlap in the middle.
        let (red, green) = (quad(0.3, -0.8), quad(0.7, -0.2));
        let (vertices, red_part, green_part) = if red_first {
            ([red, green].concat(), 0, 6)
        } else {
            ([green, red].concat(), 6, 0)
        };
        let s = scene(
            vertices,
            vec![
                Part {
                    first_index: red_part,
                    index_count: 6,
                    material: Some(0),
                },
                Part {
                    first_index: green_part,
                    index_count: 6,
                    material: Some(1),
                },
            ],
            vec![unlit([1.0, 0.0, 0.0]), unlit([0.0, 1.0, 0.0])],
        );
        let p = draw(&mut r, &s, &clip_frame());
        let at = |cx: f32| ((cx * 0.5 + 0.5) * W as f32) as u32;
        assert!(near(p.rgb(at(-0.5), H / 2), RED, 2), "red alone");
        assert!(near(p.rgb(at(0.5), H / 2), GREEN, 2), "green alone");
        assert!(
            near(p.rgb(at(-0.1), H / 2), RED, 2),
            "the overlap is red, red first: {red_first}"
        );
    }
}

#[test]
fn a_texture_is_sampled_with_its_top_row_at_the_top() {
    let mut r = renderer();
    // One quad over the whole picture; the texture is 2x2: red, green / blue, white.
    let corner = |x: f32, y: f32| vertex(x, y, 0.5, [(x + 1.0) / 2.0, (1.0 - y) / 2.0]);
    let mut s = scene(
        vec![
            corner(-1.0, -1.0),
            corner(1.0, -1.0),
            corner(-1.0, 1.0),
            corner(1.0, -1.0),
            corner(1.0, 1.0),
            corner(-1.0, 1.0),
        ],
        vec![Part {
            first_index: 0,
            index_count: 6,
            material: Some(0),
        }],
        vec![Material {
            base_color_texture: Some(TextureRef {
                texture: 0,
                transform: None,
            }),
            ..unlit([1.0; 3])
        }],
    );
    s.textures.push(lanterna_core::model3d::Texture {
        source: TextureSource::File("unused.png".into()),
        wrap_s: Wrap::Clamp,
        wrap_t: Wrap::Clamp,
        role: lanterna_core::model3d::TextureRole::Color,
    });
    r.set_scene(&s).expect("upload");
    // Before the texture arrives the mesh is white.
    let before = draw_loaded(&mut r, &clip_frame(), W, H);
    assert!(near(before.rgb(W / 4, H / 4), [255; 3], 2));
    let texel = |c: [u8; 3]| [c[0], c[1], c[2], 255];
    let rgba: Vec<u8> = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 255]]
        .into_iter()
        .flat_map(texel)
        .collect();
    r.set_texture(
        0,
        &DecodedTexture {
            width: 2,
            height: 2,
            rgba,
        },
    )
    .expect("texture");
    let p = draw_loaded(&mut r, &clip_frame(), W, H);
    // The magnified 2x2 texture is filtered: a pixel is near its texel's colour, not equal to it.
    assert!(
        near(p.rgb(W / 4, H / 4), RED, 50),
        "top left {:?}",
        p.rgb(W / 4, H / 4)
    );
    assert!(near(p.rgb(3 * W / 4, H / 4), GREEN, 50), "top right");
    assert!(
        near(p.rgb(W / 4, 3 * H / 4), [0, 0, 255], 50),
        "bottom left"
    );
    assert!(
        near(p.rgb(3 * W / 4, 3 * H / 4), [255; 3], 50),
        "bottom right"
    );
    // And the four are different from each other: the picture is not mirrored.
    assert!(p.rgb(W / 4, H / 4)[0] > p.rgb(3 * W / 4, H / 4)[0]);
}

#[test]
fn a_blended_part_shows_what_is_behind_it() {
    let mut r = renderer();
    let quad = |z: f32| {
        vec![
            vertex(-0.8, -0.8, z, [0.0; 2]),
            vertex(0.8, -0.8, z, [0.0; 2]),
            vertex(-0.8, 0.8, z, [0.0; 2]),
            vertex(0.8, -0.8, z, [0.0; 2]),
            vertex(0.8, 0.8, z, [0.0; 2]),
            vertex(-0.8, 0.8, z, [0.0; 2]),
        ]
    };
    let glass = Material {
        base_color: [0.0, 1.0, 0.0, 0.5],
        alpha: AlphaMode::Blend,
        ..unlit([0.0, 1.0, 0.0])
    };
    // The glass is nearer than the red quad.
    let s = scene(
        [quad(0.7), quad(0.3)].concat(),
        vec![
            Part {
                first_index: 0,
                index_count: 6,
                material: Some(0),
            },
            Part {
                first_index: 6,
                index_count: 6,
                material: Some(1),
            },
        ],
        vec![unlit([1.0, 0.0, 0.0]), glass],
    );
    let p = draw(&mut r, &s, &clip_frame());
    let c = p.rgb(W / 2, H / 2);
    assert!(
        c[0] > 100 && c[1] > 100 && c[2] < 30,
        "red and green mixed: {c:?}"
    );
}

/// A wireframe edge colour: the flat colour of `model.wgsl` (sRGB).
fn is_edge(c: [u8; 3]) -> bool {
    near(c, [197, 215, 236], 24)
}

#[test]
fn the_wireframe_draws_edges_not_faces_and_hides_the_lines_behind_a_face() {
    let mut r = renderer();
    let tri = |x: f32, y: f32, size: f32, z: f32| {
        vec![
            vertex(x, y, z, [0.0; 2]),
            vertex(x + size, y, z, [0.0; 2]),
            vertex(x, y + size, z, [0.0; 2]),
        ]
    };
    // A big near triangle, and a small one entirely behind it.
    let s = scene(
        [tri(-0.9, -0.9, 1.8, 0.3), tri(-0.6, -0.6, 0.4, 0.8)].concat(),
        vec![Part {
            first_index: 0,
            index_count: 6,
            material: Some(0),
        }],
        vec![Material::default()],
    );
    let frame = ModelFrame {
        wireframe: true,
        ..clip_frame()
    };
    let p = draw(&mut r, &s, &frame);
    let edges = |x0: u32, x1: u32, y0: u32, y1: u32| {
        (y0..y1)
            .flat_map(|y| (x0..x1).map(move |x| (x, y)))
            .filter(|&(x, y)| is_edge(p.rgb(x, y)))
            .count()
    };
    // The big triangle's bottom edge is at clip y = -0.9: row ~ 60 of 64.
    assert!(edges(8, 40, 58, 62) > 10, "the big triangle has edges");
    // Its inside is not filled.
    assert!(near(p.rgb(W / 4 + 4, 3 * H / 4 - 4), background(), 2) || edges(10, 24, 36, 48) > 0);
    // The small one is behind the big one's face: none of its lines show. Its box in pixels is
    // x 13..32 (clip -0.6..-0.2), rows 38..51; its lines cross the middle of the big triangle where
    // the big triangle has none.
    let inside_big = (20..24)
        .flat_map(|x| (36..44).map(move |y| (x, y)))
        .filter(|&(x, y)| is_edge(p.rgb(x, y)))
        .count();
    assert_eq!(inside_big, 0, "a hidden line shows through a face");
}

#[test]
fn the_picture_follows_a_resize_and_a_smaller_target() {
    let mut r = renderer();
    let s = scene(
        vec![
            vertex(-1.0, -1.0, 0.5, [0.0; 2]),
            vertex(1.0, -1.0, 0.5, [0.0; 2]),
            vertex(-1.0, 1.0, 0.5, [0.0; 2]),
        ],
        vec![Part {
            first_index: 0,
            index_count: 3,
            material: Some(0),
        }],
        vec![unlit([1.0, 0.0, 0.0])],
    );
    r.set_scene(&s).expect("upload");
    for (w, h) in [(96, 48), (40, 80), (96, 48)] {
        let p = draw_loaded(&mut r, &clip_frame(), w, h);
        assert_eq!((p.width, p.height), (w, h));
        assert!(near(p.rgb(w / 6, h * 5 / 6), RED, 2), "{w}x{h}");
    }
}

#[test]
fn the_camera_of_core_frames_a_cube_in_depth_zero_to_one() {
    use lanterna_core::model3d::OrbitCamera;
    let mut r = renderer();
    // A unit cube, six faces of two triangles, one colour per face.
    let faces: [([f32; 3], [f32; 3], [f32; 3]); 6] = [
        ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        ([0.0, 0.0, -1.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
        ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
        ([0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
        ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
    ];
    let mut vertices = Vec::new();
    for (n, u, v) in faces {
        let p = |a: f32, b: f32| {
            vertex(
                n[0] + u[0] * a + v[0] * b,
                n[1] + u[1] * a + v[1] * b,
                n[2] + u[2] * a + v[2] * b,
                [0.0; 2],
            )
        };
        vertices.extend([
            p(-1.0, -1.0),
            p(1.0, -1.0),
            p(1.0, 1.0),
            p(-1.0, -1.0),
            p(1.0, 1.0),
            p(-1.0, 1.0),
        ]);
    }
    let mut s = scene(
        vertices,
        vec![Part {
            first_index: 0,
            index_count: 36,
            material: Some(0),
        }],
        vec![Material::default()],
    );
    s.bounds = Bounds {
        min: [-1.0; 3],
        max: [1.0; 3],
    };
    let camera = OrbitCamera::new(&s.bounds, UpAxis::Y, 1.0);
    let view = camera.view_matrix();
    let frame = ModelFrame {
        view,
        projection: camera.projection_matrix(1.0, DepthRange::ZeroToOne),
        eye: camera.eye_position(),
        light: [0.3, 0.8, 0.5],
        wireframe: false,
        point_budget: usize::MAX,
        layers: lanterna_core::model3d::ModelLayers::ALL,
    };
    let p = draw(&mut r, &s, &frame);
    // The cube is lit, in the middle, and the corners show the background.
    assert!(near(p.rgb(0, 0), background(), 1));
    let centre = p.rgb(W / 2, H / 2);
    assert!(
        !near(centre, background(), 12),
        "the cube is in the middle: {centre:?}"
    );
    assert!(centre.iter().all(|&c| c > 20), "and lit: {centre:?}");
}

#[test]
fn a_lost_device_is_reported_not_unwrapped() {
    let e = windows::core::Error::from(windows::Win32::Graphics::Dxgi::DXGI_ERROR_DEVICE_REMOVED);
    assert!(matches!(D3dError::of("x", &e), D3dError::Lost(_)));
    let e = windows::core::Error::from(windows::Win32::Foundation::E_FAIL);
    assert!(matches!(D3dError::of("x", &e), D3dError::Failed(_)));
}

#[test]
fn a_scene_without_triangles_is_refused() {
    let mut r = renderer();
    let s = scene(vec![vertex(0.0, 0.0, 0.0, [0.0; 2])], vec![], vec![]);
    assert!(r.set_scene(&s).is_err());
    assert!(!r.has_scene());
}

/// The OpenGL renderer's pictures of the samples (`samples/_render`, made by `render_samples` of
/// the core crate) against this renderer's: the same camera and light, so what differs is the
/// renderer. Skipped without the samples.
#[test]
fn a_sample_looks_like_the_opengl_picture() {
    use lanterna_core::model3d::{self, decode_texture};
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../samples");
    let (model, reference) = (
        root.join("models/stl/3DBenchy.stl"),
        root.join("_render/benchy_mesh.png"),
    );
    if !model.is_file() || !reference.is_file() {
        eprintln!("SKIPPED: no sample or no OpenGL picture of it");
        return;
    }
    let scene = model3d::load(&model).expect("load");
    let want = decode_texture(&TextureSource::File(reference)).expect("reference");
    let (w, h) = (want.width, want.height);
    let aspect = f64::from(w) / f64::from(h);
    let camera = model3d::OrbitCamera::new(&scene.bounds, scene.up, aspect);
    let view = camera.view_matrix();
    let row = |r: usize| {
        [
            f64::from(view[r]),
            f64::from(view[4 + r]),
            f64::from(view[8 + r]),
        ]
    };
    let (right, up, back) = (row(0), row(1), row(2));
    let v: [f64; 3] = std::array::from_fn(|k| back[k] + 0.5 * up[k] - 0.4 * right[k]);
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    let frame = ModelFrame {
        view,
        projection: camera.projection_matrix(aspect, DepthRange::ZeroToOne),
        eye: camera.eye_position(),
        light: v.map(|c| (c / len) as f32),
        wireframe: false,
        point_budget: usize::MAX,
        layers: lanterna_core::model3d::ModelLayers::ALL,
    };
    let mut r = renderer();
    r.set_scene(&scene).expect("upload");
    let got = draw_loaded(&mut r, &frame, w, h);
    let mut sum = 0u64;
    let mut far = 0usize;
    for (a, b) in got
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(want.rgba.as_chunks::<4>().0)
    {
        let d = (0..3)
            .map(|k| (i32::from(a[k]) - i32::from(b[k])).unsigned_abs())
            .max()
            .unwrap();
        sum += u64::from(d);
        far += usize::from(d > 24);
    }
    let pixels = (w * h) as usize;
    let mean = sum as f64 / pixels as f64;
    eprintln!("mean difference {mean:.2}, {far} of {pixels} pixels differ by more than 24");
    assert!(mean < 3.0, "mean difference {mean}");
    assert!(far * 100 < pixels, "{far} pixels differ");
}
