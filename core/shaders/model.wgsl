// Lanterna: the shader of the 3D model viewer, written once. `core/build.rs` translates it to GLSL
// 1.50 and GLSL ES 3.00 (the OpenGL renderer in core) and to HLSL shader model 5.0 (the Direct3D 11
// renderer of the Windows app), so the platforms cannot drift apart.
// The CPU still picture (`core/src/model3d/still/shade.rs`) copies the lighting of `fs_main`: the lines it lists
// in `MIRRORED` must stay as they are, or be changed there too (a test compares them with this file).
//
// Contract, shared by both renderers (the Rust side is `model3d::shader::{FrameUniforms,
// MaterialUniforms}`):
// - Group 0 binding 0 is the per-frame block, group 1 binding 0 the per-material block, group 1
//   bindings 1 to 5 the five textures (colour, relief, metal, glow, shadow: `model3d::Slot`) and
//   bindings 6 to 10 their samplers, one each, because the wrap modes differ. In Direct3D they are
//   t0..t4 and s0..s4. A slot without a texture, or whose texture has not arrived, is bound to a
//   placeholder (`model3d::slots`), so the shader never branches on a lookup.
// - The vertex is the `Vertex` of `Scene`: position, normal, uv (origin top left, as the decoded
//   textures) and an sRGB RGBA8 colour (unorm8x4).
// - Positions are in the world: there is no model matrix. `view_proj` already holds the depth range
//   of the API (-1..1 for OpenGL, 0..1 for Direct3D); the shader writes the clip position as it is.
// - The colour and glow textures are an sRGB format (decoded by the sampler); relief and data
//   textures are not; the target is a plain UNORM format and receives sRGB-encoded colours.
// - A cloud of points has its own entry points, `point_vs` and `point_fs`, drawn with 4 vertices per
//   point (a strip, the corner comes from the vertex index) and the `Point` of `Scene` as an
//   instance: position, colour (unorm8x4, sRGB) and normal (snorm8x4, `w` 0 when there is none).
//   They read the frame block and the cloud block (group 2 binding 0, `b2` in Direct3D) only.
// - No face is culled. A model whose triangles wind the wrong way (STL and OBJ files are often
//   inside out) must not show holes or black faces, so the shader lights the side that faces the
//   eye: the geometric normal comes from the screen-space derivatives of the position (it points at
//   the eye whatever the winding), and the interpolated vertex normal is flipped to its side.
// - The layers (`frame.layers`, `frame.params.y`) are switches of what `fs_main` reads: colour off
//   is a neutral clay that keeps the alpha, relief off the vertex normal, metal off a rough
//   non-metal, glow off no emission, shadows off no occlusion. An unlit material shows its colour
//   whatever the other layers are.

struct Frame {
    view_proj: mat4x4<f32>,
    // xyz: the eye in the world.
    eye: vec4<f32>,
    // xyz: unit vector from the model towards the key light (it follows the camera).
    light: vec4<f32>,
    // xyz: the camera's right and up in the world: the sky of the ambient light is the camera's up,
    // so the shading does not depend on which axis the file calls up.
    right: vec4<f32>,
    up: vec4<f32>,
    // x: 1 when drawing the edges of the triangles (flat colour). y: the shadows layer is on.
    params: vec4<f32>,
    // 1 when the layer is on: x colour, y relief, z metal, w glow.
    layers: vec4<f32>,
}

struct Material {
    // Linear, straight alpha.
    base_color: vec4<f32>,
    // xyz: linear emissive colour (it scales the glow texture). w: the strength of the relief.
    emissive: vec4<f32>,
    // The texture transforms of the five slots, uv' = (dot(uv_x[k].xy, uv) + uv_x[k].z,
    // dot(uv_y[k].xy, uv) + uv_y[k].z): colour, relief, metal, glow, shadow.
    uv_x: array<vec4<f32>, 5>,
    uv_y: array<vec4<f32>, 5>,
    // x: metallic, y: roughness, z: the alpha cutoff of a masked material, w: how much the shadow
    // texture darkens.
    params: vec4<f32>,
    // x: unlit (1), y: masked (1), z: blended (1), w: has a relief texture (1).
    flags: vec4<f32>,
}

// What the points of a cloud are drawn with.
struct Cloud {
    // x: the diameter of a point in world units (already grown for a partial draw), y and z: the least
    // and the most it takes on the screen in pixels, w: pixels that a world unit takes at distance 1.
    size: vec4<f32>,
    // x, y: 1 / the width and the height of the viewport in pixels.
    pixel: vec4<f32>,
    // dot(position, ramp.xyz) + ramp.w: 0 at the bottom of the cloud along its up axis, 1 at the top.
    ramp: vec4<f32>,
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(2) @binding(0) var<uniform> cloud: Cloud;
@group(1) @binding(0) var<uniform> material_block: Material;
@group(1) @binding(1) var color_texture: texture_2d<f32>;
@group(1) @binding(2) var relief_texture: texture_2d<f32>;
@group(1) @binding(3) var metal_texture: texture_2d<f32>;
@group(1) @binding(4) var glow_texture: texture_2d<f32>;
@group(1) @binding(5) var shadow_texture: texture_2d<f32>;
@group(1) @binding(6) var color_sampler: sampler;
@group(1) @binding(7) var relief_sampler: sampler;
@group(1) @binding(8) var metal_sampler: sampler;
@group(1) @binding(9) var glow_sampler: sampler;
@group(1) @binding(10) var shadow_sampler: sampler;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec4<f32>,
}

struct VertexOutput {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    // Linear.
    @location(3) color: vec4<f32>,
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    return select(pow(max(c + vec3<f32>(0.055), vec3<f32>(0.0)) / 1.055, vec3<f32>(2.4)), c / 12.92, c <= vec3<f32>(0.04045));
}

fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    let x = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    return select(1.055 * pow(x, vec3<f32>(1.0 / 2.4)) - 0.055, x * 12.92, x <= vec3<f32>(0.0031308));
}

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    out.clip = frame.view_proj * vec4<f32>(in.position, 1.0);
    out.world = in.position;
    out.normal = in.normal;
    out.uv = in.uv;
    out.color = vec4<f32>(srgb_to_linear(in.color.rgb), in.color.a);
    return out;
}

// The light that comes from every direction: brighter towards the camera's up, darker below.
fn sky(direction: vec3<f32>) -> f32 {
    return mix(0.07, 0.30, 0.5 + 0.5 * dot(direction, frame.up.xyz));
}
// The texture coordinates of a slot: the transform of its two rows applied to the vertex uv.
fn slot_uv(row_x: vec4<f32>, row_y: vec4<f32>, uv: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(dot(row_x.xy, uv) + row_x.z, dot(row_y.xy, uv) + row_y.z);
}

// The light on a surface with unit normal `n` seen along `v` (unit, towards the eye): linear colour.
// The meshes and the points share it.
fn lighting(
    albedo: vec3<f32>,
    n: vec3<f32>,
    v: vec3<f32>,
    metallic: f32,
    roughness: f32,
    occlusion: f32,
    emissive: vec3<f32>,
) -> vec3<f32> {
    let key = normalize(frame.light.xyz);
    // A weak fill from the other side, a little below, so the shadow side keeps its shape.
    let fill = normalize(-0.8 * frame.right.xyz - 0.35 * frame.up.xyz + 0.5 * v);

    // The baked occlusion darkens the light that comes from every direction, not the key light.
    let ambient = sky(n) * occlusion;
    // Wrapped diffuse: the terminator is soft, nothing goes black.
    let key_diffuse = clamp((dot(n, key) + 0.2) / 1.2, 0.0, 1.0);
    let fill_diffuse = clamp(dot(n, fill), 0.0, 1.0);
    let diffuse_light = ambient + 0.66 * key_diffuse + 0.1 * fill_diffuse;
    // There is no environment to reflect, so a metal keeps most of its diffuse shading: a metal that
    // reflected nothing would be black. Dark albedos get a lift (white stays as it is), because
    // textures of stone, wood and leather would otherwise read as night.
    let diffuse_weight = 1.0 - 0.3 * metallic;
    let luminance = dot(albedo, vec3<f32>(0.2126, 0.7152, 0.0722));
    let lift = 1.0 + 0.9 * (1.0 - sqrt(clamp(luminance, 0.0, 1.0)));

    // A restrained highlight from the key light, wider on rough materials, tinted on metals.
    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let h = normalize(key + v);
    let shininess = clamp(2.0 / (roughness * roughness * roughness * roughness) - 2.0, 4.0, 400.0);
    let normalization = min((shininess + 8.0) / 25.0, 6.0);
    let highlight = pow(max(dot(n, h), 0.0), shininess) * normalization * clamp(dot(n, key) * 4.0, 0.0, 1.0);
    // What a metal shows of its surroundings.
    let reflected = reflect(-v, n);
    let surroundings = 1.6 * sky(reflected) * (1.0 - 0.5 * roughness);

    let color = albedo * diffuse_light * diffuse_weight * lift * 0.92
        + f0 * (0.32 * highlight + metallic * surroundings * occlusion)
        + emissive;
    return color;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    // The material as the layers leave it: `material` is the block with the switches applied.
    var material = material_block;
    // Everything that needs derivatives or a texture lookup comes before the first `discard`, and a
    // lookup never sits in a branch: a slot with no texture is bound to a placeholder.
    let color_uv = slot_uv(material.uv_x[0], material.uv_y[0], in.uv);
    let relief_uv = slot_uv(material.uv_x[1], material.uv_y[1], in.uv);
    let texel = textureSample(color_texture, color_sampler, color_uv);
    let relief_texel = textureSample(relief_texture, relief_sampler, relief_uv);
    let metal_texel = textureSample(
        metal_texture,
        metal_sampler,
        slot_uv(material.uv_x[2], material.uv_y[2], in.uv),
    );
    let glow_texel = textureSample(
        glow_texture,
        glow_sampler,
        slot_uv(material.uv_x[3], material.uv_y[3], in.uv),
    );
    let shadow_texel = textureSample(
        shadow_texture,
        shadow_sampler,
        slot_uv(material.uv_x[4], material.uv_y[4], in.uv),
    );
    let to_eye = frame.eye.xyz - in.world;
    let v = normalize(to_eye);
    let world_dx = dpdx(in.world);
    let world_dy = dpdy(in.world);
    // The relief's coordinates with v up the image, the way the green of a normal map points.
    let relief_up = vec2<f32>(relief_uv.x, -relief_uv.y);
    let relief_dx = dpdx(relief_up);
    let relief_dy = dpdy(relief_up);
    let face = cross(world_dx, world_dy);
    var geometric = face;
    let geometric_length = length(geometric);

    if frame.params.x > 0.5 {
        return vec4<f32>(linear_to_srgb(vec3<f32>(0.56, 0.68, 0.84)), 1.0);
    }

    // The layers. Colour off is a neutral clay that keeps the alpha, so foliage keeps its shape.
    var albedo4 = material.base_color * in.color * texel;
    if frame.layers.x < 0.5 {
        albedo4 = vec4<f32>(0.6, 0.6, 0.6, albedo4.a);
    }
    if frame.layers.z > 0.5 {
        material.params.x = material.params.x * metal_texel.b;
        material.params.y = material.params.y * metal_texel.g;
    } else {
        material.params.x = 0.0;
        material.params.y = 0.7;
    }
    if frame.layers.w > 0.5 {
        material.emissive = vec4<f32>(material.emissive.xyz * glow_texel.rgb, material.emissive.w);
    } else {
        material.emissive = vec4<f32>(0.0, 0.0, 0.0, material.emissive.w);
    }
    var occlusion = 1.0;
    if frame.params.y > 0.5 {
        occlusion = 1.0 - material.params.w * (1.0 - shadow_texel.r);
    }

    if material.flags.y > 0.5 && albedo4.a < material.params.z {
        discard;
    }
    var alpha = 1.0;
    if material.flags.z > 0.5 {
        alpha = albedo4.a;
    }
    let albedo = albedo4.rgb;
    if material.flags.x > 0.5 {
        return vec4<f32>(linear_to_srgb(albedo + material.emissive.xyz), alpha);
    }

    // The side that faces the eye.
    if geometric_length > 1e-30 {
        geometric = geometric / geometric_length;
        if dot(geometric, v) < 0.0 {
            geometric = -geometric;
        }
    } else {
        geometric = v;
    }
    var n = in.normal;
    let n_length = length(n);
    // -1 when the vertex normal pointed away from the eye and was turned round: glTF turns the
    // whole frame of a back face, so the bend of the relief turns with it.
    var side = 1.0;
    if n_length > 1e-6 {
        n = n / n_length;
        if dot(n, geometric) < 0.0 {
            n = -n;
            side = -1.0;
        }
    } else {
        n = geometric;
    }

    // Relief: the normal map bends the normal in the frame of the surface, worked out from how the
    // position and the texture coordinates change across the screen (the vertex has no tangent).
    if material.flags.w > 0.5 && frame.layers.y > 0.5 {
        let across_y = cross(world_dy, n);
        let across_x = cross(n, world_dx);
        // The frame comes out turned around when the screen's winding is opposite to the normal's
        // (a target drawn upside down, Direct3D's rows): turn it back.
        let handed = select(-1.0, 1.0, dot(face, n) >= 0.0);
        let tangent = (across_y * relief_dx.x + across_x * relief_dy.x) * handed;
        let bitangent = (across_y * relief_dx.y + across_x * relief_dy.y) * handed;
        let largest = max(dot(tangent, tangent), dot(bitangent, bitangent));
        if largest > 1e-30 {
            let k = inverseSqrt(largest) * material.emissive.w;
            let bend = relief_texel.xyz * 2.0 - 1.0;
            n = normalize(tangent * (k * bend.x * side) + bitangent * (k * bend.y * side) + n * bend.z);
        }
    }

    let metallic = clamp(material.params.x, 0.0, 1.0);
    let roughness = clamp(material.params.y, 0.06, 1.0);
    return vec4<f32>(
        linear_to_srgb(lighting(albedo, n, v, metallic, roughness, occlusion, material.emissive.xyz)),
        alpha,
    );
}

struct PointInput {
    @builtin(vertex_index) corner: u32,
    @location(0) position: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) normal: vec4<f32>,
}

struct PointOutput {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    // xyz: the normal, w: 1 when the point has one.
    @location(1) normal: vec4<f32>,
    // Linear.
    @location(2) color: vec3<f32>,
    // xy: where on the quad (-1..1), z: its diameter in pixels.
    @location(3) quad: vec3<f32>,
}

// A point is a quad that faces the camera, 4 vertices of a strip. Its size in the world is the
// density of the cloud, kept between a least and a most number of pixels so that it neither
// vanishes in the distance nor swallows the screen close up.
@vertex
fn point_vs(in: PointInput) -> PointOutput {
    var out: PointOutput;
    let corner = vec2<f32>(f32(in.corner & 1u), f32((in.corner >> 1u) & 1u)) * 2.0 - vec2<f32>(1.0);
    var clip = frame.view_proj * vec4<f32>(in.position, 1.0);
    let pixels = clamp(cloud.size.x * cloud.size.w / max(clip.w, 1e-6), cloud.size.y, cloud.size.z);
    clip = vec4<f32>(clip.xy + corner * pixels * cloud.pixel.xy * clip.w, clip.z, clip.w);
    out.clip = clip;
    out.world = in.position;
    out.normal = in.normal;
    var color = srgb_to_linear(in.color.rgb);
    if frame.layers.x < 0.5 {
        // Colour off: clay, and a point with no normal keeps the ramp so the shape still reads.
        if in.normal.w < 0.5 {
            let t = clamp(dot(in.position, cloud.ramp.xyz) + cloud.ramp.w, 0.0, 1.0);
            color = srgb_to_linear(vec3<f32>((110.0 + 120.0 * t) / 255.0));
        } else {
            color = vec3<f32>(0.6);
        }
    }
    out.color = color;
    out.quad = vec3<f32>(corner, pixels);
    return out;
}

@fragment
fn point_fs(in: PointOutput) -> @location(0) vec4<f32> {
    // A big point is a disc; a small one stays a square, which is what the eye expects of a pixel.
    if in.quad.z > 3.0 && dot(in.quad.xy, in.quad.xy) > 1.0 {
        discard;
    }
    let albedo = in.color;
    if in.normal.w < 0.5 {
        return vec4<f32>(linear_to_srgb(albedo), 1.0);
    }
    let v = normalize(frame.eye.xyz - in.world);
    var n = normalize(in.normal.xyz);
    if dot(n, v) < 0.0 {
        n = -n;
    }
    return vec4<f32>(linear_to_srgb(lighting(albedo, n, v, 0.0, 1.0, 1.0, vec3<f32>(0.0))), 1.0);
}
