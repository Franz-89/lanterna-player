// Lanterna: the shader of the 3D model viewer, written once. `core/build.rs` translates it to GLSL
// 1.50 and GLSL ES 3.00 (the OpenGL renderer in core) and to HLSL shader model 5.0 (the Direct3D 11
// renderer of the Windows app), so the platforms cannot drift apart.
// The CPU still picture (`core/src/model3d/still/shade.rs`) copies the lighting of `fs_main`: the lines it lists
// in `MIRRORED` must stay as they are, or be changed there too (a test compares them with this file).
//
// Contract, shared by both renderers (the Rust side is `model3d::shader::{FrameUniforms,
// MaterialUniforms}`):
// - Group 0 binding 0 is the per-frame block, group 1 binding 0 the per-material block, group 1
//   binding 1 the base colour texture and binding 2 its sampler. A part without a texture is drawn
//   with a 1x1 white texture, so the shader never branches on it.
// - The vertex is the `Vertex` of `Scene`: position, normal, uv (origin top left, as the decoded
//   textures) and an sRGB RGBA8 colour (unorm8x4).
// - Positions are in the world: there is no model matrix. `view_proj` already holds the depth range
//   of the API (-1..1 for OpenGL, 0..1 for Direct3D); the shader writes the clip position as it is.
// - The base colour texture is an sRGB format (decoded by the sampler); the target is a plain UNORM
//   format and receives sRGB-encoded colours.
// - No face is culled. A model whose triangles wind the wrong way (STL and OBJ files are often
//   inside out) must not show holes or black faces, so the shader lights the side that faces the
//   eye: the geometric normal comes from the screen-space derivatives of the position (it points at
//   the eye whatever the winding), and the interpolated vertex normal is flipped to its side.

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
    // x: 1 when drawing the edges of the triangles (flat colour).
    params: vec4<f32>,
}

struct Material {
    // Linear, straight alpha.
    base_color: vec4<f32>,
    // xyz: linear emissive colour.
    emissive: vec4<f32>,
    // The texture transform, uv' = (dot(row_x.xy, uv) + row_x.z, dot(row_y.xy, uv) + row_y.z).
    uv_x: vec4<f32>,
    uv_y: vec4<f32>,
    // x: metallic, y: roughness, z: the alpha cutoff of a masked material.
    params: vec4<f32>,
    // x: unlit (1), y: masked (1), z: blended (1).
    flags: vec4<f32>,
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(1) @binding(0) var<uniform> material: Material;
@group(1) @binding(1) var base_texture: texture_2d<f32>;
@group(1) @binding(2) var base_sampler: sampler;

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

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    // Everything that needs derivatives or a texture lookup comes before the first `discard`.
    let uv = vec2<f32>(
        dot(material.uv_x.xy, in.uv) + material.uv_x.z,
        dot(material.uv_y.xy, in.uv) + material.uv_y.z,
    );
    let texel = textureSample(base_texture, base_sampler, uv);
    let to_eye = frame.eye.xyz - in.world;
    let v = normalize(to_eye);
    var geometric = cross(dpdx(in.world), dpdy(in.world));
    let geometric_length = length(geometric);

    if frame.params.x > 0.5 {
        return vec4<f32>(linear_to_srgb(vec3<f32>(0.56, 0.68, 0.84)), 1.0);
    }

    let albedo4 = material.base_color * in.color * texel;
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
    if n_length > 1e-6 {
        n = n / n_length;
        if dot(n, geometric) < 0.0 {
            n = -n;
        }
    } else {
        n = geometric;
    }

    let metallic = clamp(material.params.x, 0.0, 1.0);
    let roughness = clamp(material.params.y, 0.06, 1.0);
    let key = normalize(frame.light.xyz);
    // A weak fill from the other side, a little below, so the shadow side keeps its shape.
    let fill = normalize(-0.8 * frame.right.xyz - 0.35 * frame.up.xyz + 0.5 * v);

    let ambient = sky(n);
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
        + f0 * (0.32 * highlight + metallic * surroundings)
        + material.emissive.xyz;
    return vec4<f32>(linear_to_srgb(color), alpha);
}
