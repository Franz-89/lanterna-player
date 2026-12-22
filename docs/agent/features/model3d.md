---
type: Agent Card
title: 3D model loading
description: Core module that loads STL, PLY, OBJ and glTF files into one GPU-ready Scene, with format sniffing, generated normals and texture decoding.
tags: [model3d, stl, ply, normals, textures, bench, resource, robustness]
status: active
source_kind: agent-written
timestamp: 2026-12-22T14:10:37+01:00
covers: [core/src/model3d.rs, core/src/model3d/**, core/tests/model3d_bench.rs]
src_hash: 11c33932d2ff
---
PURPOSE: Open a 3D model as fast as a picture: read the file once, parse on all cores, hand the renderer one interleaved vertex buffer and one u32 index buffer it can upload as is. View only, no mpv.
ENTRY: `model3d::OrbitCamera` → `core/src/model3d/camera.rs`; matrices and vectors → `core/src/model3d/math.rs`. `model3d::load(path)` and `model3d::load_bytes(bytes, format, base_dir)` → `core/src/model3d.rs`; `model3d::decode_texture` / `decode_all` → `core/src/model3d/texture.rs`; `lanterna_core::model3d` is not re-exported at the crate root.
FLOW:
1. `load` → `std::fs::read` → `format::sniff(bytes, format_of_path)` → `load_bytes` → `stl::load` | `ply::load` | `obj::load` | `gltf::load`.
2. STL and PLY fill `mesh::MeshBuild` (vertices, indices, `has_normals`) → `MeshBuild::finish`: index range check → `normals::generate` when the file had no normals → one default `Part` → bounds.
3. `normals::generate`: weld equal positions → area-weighted face normals → corners of a welded position grouped → each corner averages the faces within the crease angle → corners with equal normal, uv and colour share an output vertex.
4. Textures stay undecoded in `Scene::textures`; the app calls `decode_all` (parallel) after the first frame.
DATA:
- `Scene`: `Vec<Vertex>` (`#[repr(C)]`, 36 bytes: position, normal, uv, RGBA8 colour that multiplies the base colour), `Vec<u32>` triangle indices, `Vec<Part>` (index range + `Option<material>`, `None` = default), `Vec<Material>`, `Vec<Texture>`, `Bounds`, `UpAxis`, `Vec<Warning>`.
- `Material` mirrors glTF metallic-roughness; `TextureRef` carries an optional `KHR_texture_transform`; `TextureSource` is a file path or embedded bytes.
- Colour: `Material::base_color` and `emissive` are linear `f32`; `Vertex::color` is sRGB-encoded `u8` like the textures, alpha linear. `color.rs` converts: OBJ `Kd` / `Ke` sRGB to linear, OBJ and PLY vertex colours stay as written, glTF `COLOR_0` linear to sRGB (4096-step table).
- UV origin is the top left for every format (OBJ and PLY flip v, glTF is native).
- Up axis: STL Z, PLY Y, OBJ Y, glTF Y.
- Format detection: `format::EXTENSIONS` (obj, stl, ply, gltf, glb) is the single list core's model extension list is to be built from.
- Camera: `OrbitCamera` is the pure-maths turntable camera all three apps drive: `new(bounds, up, aspect)` / `fit` frame the bounding sphere (yaw 30, pitch 20, also the reset target); `begin_drag`, `orbit_drag(_at)` (full width = 180 degrees, via `video360::look::drag_to_angles`), `release(now)` (`look::Inertia`, `look::Sample`), `pan_drag`, `zoom_at(steps, pointer, viewport)` (`look::ZOOM_STEP` per step, keeps the point under the pointer fixed), `key_orbit` (`look::KEY_STEP_DEG`), `reset_animated` + `tick(dt)` (250 ms, shortest yaw path) and `is_animating`. Output: `view_matrix`, `projection_matrix(aspect, DepthRange)`, `eye_position`, `near_far` (bracket the model sphere around the eye, near >= radius/1000). Y-up fronts face +Z, Z-up fronts face -Y; pitch is limited to 85 degrees. `math` is column-major `Mat4 = [f32; 16]` (`m[col*4+row]`, right-handed, camera looks down -Z, `DepthRange::MinusOneToOne` for OpenGL, `ZeroToOne` for D3D/Metal): `look_at`, `perspective`, `multiply`, `inverse`, `normal_matrix`, `transform_point`.
CONTRACT:
- `ModelError`: `Io`, `Unsupported(feature name)`, `Malformed(message with line or element)`, `Empty`. A PLY without faces is `Unsupported("point clouds")`.
- Every loader returns bounds and at least one part, or `Empty`.
- STL: binary when the size is exactly 84 + 50 n (also when the header says `solid`), ASCII when the text starts with `solid`, otherwise binary (padding allowed). File normals ignored.
- PLY: ascii, binary little and big endian; unknown elements and list properties skipped; vertex colours (uchar, ushort or float), uv from `s,t` / `u,v` / `texture_u,texture_v` (v flipped); face lists `vertex_indices` / `vertex_index` of any count and index type, polygons as fans; faces with fewer than three vertices become a `Warning::Skipped`.
- OBJ (`obj.rs`, `obj/parse.rs`, `obj/mtl.rs`): `v` (with optional `r g b`), `vt` (v flipped to a top-left origin), `vn`, `f` in every `v`, `v/vt`, `v//vn`, `v/vt/vn` form with negative indices, polygons as fans; `\` continuations, CRLF, BOM; `o g s` ignored, `l` and `p` counted in a `Warning::Skipped`. Up axis Y. No `vt` and no `vn`: positions are the vertices; otherwise one vertex per distinct `(v, vt, vn)` (Fx-hashed). File normals are used only when every corner has one, else all are generated (`vn` then ignored). One `Part` per `usemtl` run (adjacent equal runs merge; a name missing from the MTL means the default material).
- MTL: `newmtl`, `Kd`, `Ke`, `d` / `Tr` (below 1 → `AlphaMode::Blend`), `Ns` → `roughness = sqrt(2 / (Ns + 2))`, `illum 0` → unlit, `map_Kd` (options skipped, `-clamp on` clamps, name may hold spaces, `\` → `/`, textures shared by path and wrap). `mtllib` may list several files (a name ends at a token ending in `.mtl`). A missing MTL or texture is a `Warning::MissingFile`; the model still loads.
- glTF/glb: the `gltf` crate (no `import`) parses JSON only; buffers (BIN chunk borrowed, data URIs, files next to the model) and images are resolved in `model3d/gltf/` (`uri`, `accessor`, `node`, `material`). Default scene, node transforms applied (mirroring flips winding), mesh instances expanded, one `Part` per primitive (adjacent equal materials merge), accessors read straight into the vertex buffer (any component type, normalized, `byteStride`, sparse), one rayon job per primitive above `PARALLEL_MIN_TRIANGLES`. Triangles, strips and fans only (points/lines → `Warning::Skipped`). Normals from the file only if every primitive has them, else generated for all. UV set 0, `COLOR_0`, base colour texture with `KHR_texture_transform`, unlit, alpha mode; other UV sets → warning. Draco, meshopt or any unknown required extension → `Unsupported(name)`; unknown used extension → `Warning::IgnoredExtension`. Missing texture file → `Warning::MissingFile`; missing buffer file → `Malformed`.
- `decode_texture`: PNG and JPEG by magic bytes, never by extension or mime; WebP and KTX2 → `Unsupported`; result is RGBA8, rows top to bottom. Images above 8192 x 8192 pixels are refused from the header before any pixel buffer exists; decoder allocation limits are set; JPEG decodes into one buffer and is spread to RGBA in place.
- Hostile files: models come from the internet, so every failure is a `ModelError`, never a panic, hang, network access or unbounded allocation. `model3d/robustness.rs` cuts and mutates a fixture of every format (fixed seed) and demands no panic.
- External files (MTL libraries, textures, glTF buffers and images) go through `model3d/resource.rs` only: `resolve(base, name)` turns `\` into `/`, keeps relative names (subfolders, `..`) and reduces any rooted name (`/x`, `C:`, `//server`, `\\?\`, on every platform) to its last component beside the model; glTF URIs are percent-decoded first; `read(path, limit)` takes regular files only (checked before and after opening) and enforces the limit while reading (MTL 16 MB, texture 256 MB, glTF buffer 2 GB).
- Limits: PLY header 1 MB, 64 elements, 256 properties each, and a header count must fit in the bytes that remain; MTL 16 libraries, 1024 textures, 65536 materials (more → `Warning::Skipped`); glTF 2^25 vertices and 2^26 indices counted over every placement of every mesh from the declared counts while the node tree is walked, at most 2^18 placements; a glTF position or index accessor without buffer view (and without sparse values, or sparse over 2^20 elements) skips its primitive with a `Warning::Skipped`.
RULES:
- Parse `&[u8]` without per-line `String`s; reserve only from counts that fit in the bytes that remain; parallelise only above `mesh::PARALLEL_MIN_TRIANGLES` (or a quarter of it in elements).
- OBJ above 4 MB is cut at line boundaries (never inside a `\` continuation), chunks parse in parallel to arrays of their own and merge in file order; relative indices are stored chunk-relative and fixed up with prefix counts. Floats use an own decimal fast path (can differ from `str::parse` in the last `f32` bit).
- Output must not depend on thread count: `normals` visits groups and corners in index order; the weld keeps the lowest vertex index.
- `normals::generate` keeps the length and corner order of the index buffer, so parts stay valid; vertices unused by any triangle are dropped.
- Vertices that differ in uv or colour stay separate even at one position (texture seams).
- A new triangle-mesh loader builds a `MeshBuild`; do not repeat bounds, part or normal code.
- Number parsing lives in `scan.rs` (`Cursor`, `Tokens`, `parse_f32`, `parse_i64`); OBJ, MTL, PLY and ASCII STL use it, no loader parses numbers on its own.
- Allocations are sized from bytes the file really has, never from a count it declares.
- `Bounds::center` and `radius` compute in `f64`; `OrbitCamera` clamps radius to 1e-30..1e30, falls back to a unit sphere for a degenerate box and ignores non-finite input, so matrices are never NaN.
GOTCHAS:
- `model3d/gltf.rs` shares its name with the `gltf` crate: inside `model3d.rs` write `::gltf::` for the crate.
- The crate `image` is written `::image::` inside this module (core also has its own `image` module).
- ASCII PLY elements are read line by line (one element per line); a list wrapped over several lines fails.
- Groups of more than 256 corners at one position skip the crease test (degenerate fans).
- 1 M triangle binary STL measures about 70 ms on the Ryzen 5 3600 (`synthetic_stl_1m` in the bench); the passes of `normals::generate` are memory bound, so avoid new full-size arrays.
CHANGE: new format → `model3d/<format>.rs` with `pub(super) fn load`, a `ModelFormat` variant, `format::sniff`, `load_bytes`, `EXTENSIONS`. New loader tests → `model3d/<format>/tests.rs`; shared fixtures → `model3d/testing.rs`. Verify with `cargo test -p lanterna-core model3d`; speed with `cargo test -p lanterna-core --release --test model3d_bench -- --ignored --nocapture` (walks `samples/models/`, or `LANTERNA_MODELS`; skips with `SKIPPED:` when missing).
SEE: features/image-formats, system/repo-conventions
