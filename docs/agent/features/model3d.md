---
type: Agent Card
title: 3D model loading
description: Core module that loads STL and PLY files (OBJ and glTF are stubs) into one GPU-ready Scene, with format sniffing, generated normals and texture decoding.
tags: [model3d, stl, ply, normals, textures, bench]
status: active
source_kind: agent-written
timestamp: 2026-12-22T13:09:33+01:00
covers: [core/src/model3d.rs, core/src/model3d/**, core/tests/model3d_bench.rs]
src_hash: bdf729ce10e5
---
PURPOSE: Open a 3D model as fast as a picture: read the file once, parse on all cores, hand the renderer one interleaved vertex buffer and one u32 index buffer it can upload as is. View only, no mpv.
ENTRY: `model3d::load(path)` and `model3d::load_bytes(bytes, format, base_dir)` → `core/src/model3d.rs`; `model3d::decode_texture` / `decode_all` → `core/src/model3d/texture.rs`; `lanterna_core::model3d` is not re-exported at the crate root.
FLOW:
1. `load` → `std::fs::read` → `format::sniff(bytes, format_of_path)` → `load_bytes` → `stl::load` | `ply::load` | `obj::load` | `gltf::load`.
2. STL and PLY fill `mesh::MeshBuild` (vertices, indices, `has_normals`) → `MeshBuild::finish`: index range check → `normals::generate` when the file had no normals → one default `Part` → bounds.
3. `normals::generate`: weld equal positions → area-weighted face normals → corners of a welded position grouped → each corner averages the faces within the crease angle → corners with equal normal, uv and colour share an output vertex.
4. Textures stay undecoded in `Scene::textures`; the app calls `decode_all` (parallel) after the first frame.
DATA:
- `Scene`: `Vec<Vertex>` (`#[repr(C)]`, 36 bytes: position, normal, uv, RGBA8 colour that multiplies the base colour), `Vec<u32>` triangle indices, `Vec<Part>` (index range + `Option<material>`, `None` = default), `Vec<Material>`, `Vec<Texture>`, `Bounds`, `UpAxis`, `Vec<Warning>`.
- `Material` mirrors glTF metallic-roughness; `TextureRef` carries an optional `KHR_texture_transform`; `TextureSource` is a file path or embedded bytes.
- Up axis: STL Z, PLY Y.
- Format detection: `format::EXTENSIONS` (obj, stl, ply, gltf, glb) is the single list core's model extension list is to be built from.
CONTRACT:
- `ModelError`: `Io`, `Unsupported(feature name)`, `Malformed(message with line or element)`, `Empty`. A PLY without faces is `Unsupported("point clouds")`.
- Every loader returns bounds and at least one part, or `Empty`.
- STL: binary when the size is exactly 84 + 50 n (also when the header says `solid`), ASCII when the text starts with `solid`, otherwise binary (padding allowed). File normals ignored.
- PLY: ascii, binary little and big endian; unknown elements and list properties skipped; vertex colours (uchar, ushort or float), uv from `s,t` / `u,v` / `texture_u,texture_v`; face lists `vertex_indices` / `vertex_index` of any count and index type, polygons as fans; faces with fewer than three vertices become a `Warning::Skipped`.
- `decode_texture`: PNG and JPEG by magic bytes, never by extension or mime; WebP and KTX2 → `Unsupported`; result is RGBA8, rows top to bottom.
RULES:
- Parse `&[u8]` without per-line `String`s; reserve from header counts; parallelise only above `mesh::PARALLEL_MIN_TRIANGLES` (or a quarter of it in elements).
- Output must not depend on thread count: `normals` visits groups and corners in index order; the weld keeps the lowest vertex index.
- `normals::generate` keeps the length and corner order of the index buffer, so parts stay valid; vertices unused by any triangle are dropped.
- Vertices that differ in uv or colour stay separate even at one position (texture seams).
- A new triangle-mesh loader builds a `MeshBuild`; do not repeat bounds, part or normal code.
GOTCHAS:
- `model3d/gltf.rs` shares its name with the `gltf` crate: inside `model3d.rs` write `::gltf::` for the crate.
- The crate `image` is written `::image::` inside this module (core also has its own `image` module).
- ASCII PLY elements are read line by line (one element per line); a list wrapped over several lines fails.
- Groups of more than 256 corners at one position skip the crease test (degenerate fans).
- 1 M triangle soup (binary STL) measures about 120 ms on the Ryzen 5 3600; the passes of `normals::generate` are memory bound.
CHANGE: new format → `model3d/<format>.rs` with `pub(super) fn load`, a `ModelFormat` variant, `format::sniff`, `load_bytes`, `EXTENSIONS`. New loader tests → `model3d/<format>/tests.rs`; shared fixtures → `model3d/testing.rs`. Verify with `cargo test -p lanterna-core model3d`; speed with `cargo test -p lanterna-core --release --test model3d_bench -- --ignored --nocapture` (walks `samples/models/`, or `LANTERNA_MODELS`; skips with `SKIPPED:` when missing).
SEE: features/image-formats, system/repo-conventions
