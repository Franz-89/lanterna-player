//! Translates `core/shaders/model.wgsl` with `naga`: GLSL 1.50 (OpenGL 3.2 core), GLSL ES 3.00 and
//! HLSL shader model 5.0. Included with `#[path]` by every build script that needs the text:
//! `core/build.rs` (the OpenGL renderer and the constants of `model3d::shader`) and the Windows
//! app's build script (it compiles the HLSL to bytecode, so the first model opens without compiling
//! shaders).
//!
//! The output is deterministic: no map is iterated in an order that varies, and nothing records a
//! time or a path. An error in the WGSL is a readable message with the line, never a panic here.

use naga::back::{glsl, hlsl};
use naga::front::wgsl;
use naga::valid::{Capabilities, ModuleInfo, ValidationFlags, Validator};
use naga::{Module, ResourceBinding, ShaderStage};

pub const VERTEX_ENTRY: &str = "vs_main";
pub const FRAGMENT_ENTRY: &str = "fs_main";
pub const POINT_VERTEX_ENTRY: &str = "point_vs";
pub const POINT_FRAGMENT_ENTRY: &str = "point_fs";

/// The entry points of one GLSL program and what it must have: vertex attributes and samplers.
struct Entries {
    vertex: &'static str,
    fragment: &'static str,
    attributes: usize,
    samplers: usize,
}

const MODEL: Entries = Entries {
    vertex: VERTEX_ENTRY,
    fragment: FRAGMENT_ENTRY,
    attributes: 4,
    samplers: TEXTURE_SLOTS as usize,
};
const POINTS: Entries = Entries {
    vertex: POINT_VERTEX_ENTRY,
    fragment: POINT_FRAGMENT_ENTRY,
    attributes: 3,
    samplers: 0,
};

/// One shader stage translated to GLSL.
pub struct GlslStage {
    pub source: String,
}

/// A vertex and a fragment stage, with the names the host binds by (GLSL 1.50 and ES 3.00 have no
/// binding qualifiers for blocks and samplers, and 1.50 none for attribute locations).
pub struct GlslProgram {
    pub vertex: GlslStage,
    pub fragment: GlslStage,
    /// `(name of the input in the vertex stage, WGSL @location)`.
    pub attributes: Vec<(String, u32)>,
    /// `(name of a uniform block, WGSL group)`; one block per group, in both stages (a block that
    /// both stages use has one name per stage).
    pub blocks: Vec<(String, u32)>,
    /// The combined textures and samplers of group 1, one per slot, in the order of the WGSL
    /// bindings of the textures: `(name, WGSL group, WGSL binding of the texture)`.
    pub samplers: Vec<(String, u32, u32)>,
}

pub struct ModelShaders {
    pub glsl150: GlslProgram,
    pub gles300: GlslProgram,
    /// The same two flavours for the points of a cloud.
    pub points150: GlslProgram,
    pub points_es300: GlslProgram,
    /// Shader model 5.0 text with the entry points of the meshes ([`VERTEX_ENTRY`], [`FRAGMENT_ENTRY`])
    /// and of the points ([`POINT_VERTEX_ENTRY`], [`POINT_FRAGMENT_ENTRY`]). Registers: `b0` frame,
    /// `b1` material, `b2` cloud, `t0` to `t4` the textures of the slots, `s0` to `s4` their samplers.
    /// The vertex inputs are the semantic `LOC` with index 0 to 3 (0 to 2 for a point).
    pub hlsl: String,
}

/// The WGSL constant buffer bindings and the Direct3D registers they become.
const HLSL_BINDINGS: [(u32, u32, hlsl::BindTarget); 3] = [
    (0, 0, hlsl_target(0)),
    (1, 0, hlsl_target(1)),
    (2, 0, hlsl_target(2)),
];
/// The texture slots: the textures are WGSL group 1 bindings 1 to 5 (registers `t0` to `t4`), their
/// samplers bindings 6 to 10 (`s0` to `s4`).
const TEXTURE_SLOTS: u32 = 5;
const FIRST_TEXTURE_BINDING: u32 = 1;
const FIRST_SAMPLER_BINDING: u32 = 6;

const fn hlsl_target(register: u32) -> hlsl::BindTarget {
    hlsl::BindTarget {
        space: 0,
        register,
        binding_array_size: None,
        dynamic_storage_buffer_offsets_index: None,
        restrict_indexing: false,
    }
}

fn parse(wgsl_source: &str) -> Result<(Module, ModuleInfo), String> {
    let module = wgsl::parse_str(wgsl_source).map_err(|e| {
        format!(
            "core/shaders/model.wgsl:\n{}",
            e.emit_to_string(wgsl_source)
        )
    })?;
    let info = Validator::new(ValidationFlags::all(), Capabilities::empty())
        .validate(&module)
        .map_err(|e| {
            format!(
                "core/shaders/model.wgsl does not validate: {}",
                e.as_inner()
            )
        })?;
    Ok((module, info))
}

fn glsl_stage(
    module: &Module,
    info: &ModuleInfo,
    version: glsl::Version,
    stage: ShaderStage,
    entry: &str,
) -> Result<(String, glsl::ReflectionInfo), String> {
    let options = glsl::Options {
        version,
        // The clip position is written as given: each renderer supplies the depth range of its API.
        writer_flags: glsl::WriterFlags::empty(),
        binding_map: Default::default(),
        zero_initialize_workgroup_memory: false,
    };
    let pipeline = glsl::PipelineOptions {
        shader_stage: stage,
        entry_point: entry.to_string(),
        multiview: None,
    };
    let mut source = String::new();
    let reflection = glsl::Writer::new(
        &mut source,
        module,
        info,
        &options,
        &pipeline,
        Default::default(),
    )
    .and_then(|mut writer| writer.write())
    .map_err(|e| format!("GLSL for `{entry}`: {e}"))?;
    Ok((source, reflection))
}

/// `group` and `binding` of `_group_G_binding_B_vs`-style names.
fn group_binding(name: &str) -> Option<(u32, u32)> {
    let rest = name.strip_prefix("_group_")?;
    let (group, rest) = rest.split_once("_binding_")?;
    let binding: String = rest.chars().take_while(char::is_ascii_digit).collect();
    Some((group.parse().ok()?, binding.parse().ok()?))
}

fn glsl_program(
    module: &Module,
    info: &ModuleInfo,
    version: glsl::Version,
    entries: &Entries,
) -> Result<GlslProgram, String> {
    let (vertex, _) = glsl_stage(module, info, version, ShaderStage::Vertex, entries.vertex)?;
    let (fragment, _) = glsl_stage(
        module,
        info,
        version,
        ShaderStage::Fragment,
        entries.fragment,
    )?;
    // `in vec3 _p2vs_location0;` (and `layout(location = 0) in ...` when the version has locations).
    let mut attributes: Vec<(String, u32)> = vertex
        .lines()
        .filter_map(|line| {
            let name = line.trim_end().strip_suffix(';')?.rsplit(' ').next()?;
            let location = name.strip_prefix("_p2vs_location")?.parse().ok()?;
            (line.contains(" in ") || line.starts_with("in ")).then(|| (name.to_string(), location))
        })
        .collect();
    attributes.sort_by_key(|(_, location)| *location);
    let mut blocks = Vec::new();
    let mut samplers: Vec<(String, u32, u32)> = Vec::new();
    for text in [&vertex, &fragment] {
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("layout(std140) uniform ") {
                // `layout(std140) uniform Frame_block_0Vertex { Frame _group_0_binding_0_vs; };`
                let name = rest.split_whitespace().next().unwrap_or_default();
                let instance = rest
                    .split('{')
                    .nth(1)
                    .and_then(|body| body.split_whitespace().nth(1));
                let (group, _) = instance
                    .and_then(|i| group_binding(i.trim_end_matches(';')))
                    .ok_or_else(|| format!("GLSL: cannot read the uniform block in `{line}`"))?;
                blocks.push((name.to_string(), group));
            } else if line.starts_with("uniform ") && line.contains("sampler2D ") {
                // `uniform sampler2D _group_1_binding_1_fs;` (`uniform highp sampler2D ...` on ES).
                let name = line
                    .trim_end()
                    .trim_end_matches(';')
                    .rsplit(' ')
                    .next()
                    .unwrap_or_default();
                let (group, binding) = group_binding(name)
                    .ok_or_else(|| format!("GLSL: cannot read the sampler in `{line}`"))?;
                samplers.push((name.to_string(), group, binding));
            }
        }
    }
    if attributes.len() != entries.attributes {
        return Err(format!(
            "GLSL: expected {} vertex attributes for `{}`, naga reported {attributes:?}",
            entries.attributes, entries.vertex
        ));
    }
    if blocks.len() < 2 {
        return Err(format!(
            "GLSL: expected the frame block and one more, found {blocks:?}"
        ));
    }
    samplers.sort_by_key(|(_, _, binding)| *binding);
    if samplers.len() != entries.samplers {
        return Err(format!(
            "GLSL: expected {} sampler2D for `{}`, found {samplers:?}",
            entries.samplers, entries.fragment
        ));
    }
    Ok(GlslProgram {
        vertex: GlslStage { source: vertex },
        fragment: GlslStage { source: fragment },
        attributes,
        blocks,
        samplers,
    })
}

/// naga's HLSL always indexes a heap of samplers (a Direct3D 12 idea that shader model 5.0 cannot
/// compile): the samplers become plain `SamplerState`s in registers `s0` to `s4`, in the order the
/// shader declares them (colour, relief, metal, glow, shadow).
fn plain_sampler(text: &str) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut replaced = 0u32;
    for line in text.lines() {
        if line.starts_with("SamplerState nagaSamplerHeap")
            || line.starts_with("SamplerComparisonState nagaComparisonSamplerHeap")
            || line.starts_with("StructuredBuffer<uint> naga")
        {
            continue;
        }
        if let Some(rest) = line.strip_prefix("static const SamplerState ") {
            let name = rest.split_whitespace().next().unwrap_or_default();
            out.push_str(&format!("SamplerState {name} : register(s{replaced});\n"));
            replaced += 1;
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    if replaced != TEXTURE_SLOTS || out.contains("nagaSamplerHeap") || out.contains("space") {
        return Err("HLSL: naga's output no longer has the shape `plain_sampler` expects".into());
    }
    Ok(out)
}

/// Translates the shader. `Err` carries a message fit to print as it is.
pub fn generate(wgsl_source: &str) -> Result<ModelShaders, String> {
    let (module, info) = parse(wgsl_source)?;
    let desktop = glsl::Version::Desktop(150);
    let embedded = glsl::Version::new_gles(300);
    let glsl150 = glsl_program(&module, &info, desktop, &MODEL)?;
    let gles300 = glsl_program(&module, &info, embedded, &MODEL)?;
    let points150 = glsl_program(&module, &info, desktop, &POINTS)?;
    let points_es300 = glsl_program(&module, &info, embedded, &POINTS)?;

    let mut options = hlsl::Options {
        shader_model: hlsl::ShaderModel::V5_0,
        fake_missing_bindings: false,
        ..Default::default()
    };
    for (group, binding, target) in HLSL_BINDINGS {
        options
            .binding_map
            .insert(ResourceBinding { group, binding }, target);
    }
    for slot in 0..TEXTURE_SLOTS {
        options.binding_map.insert(
            ResourceBinding {
                group: 1,
                binding: FIRST_TEXTURE_BINDING + slot,
            },
            hlsl_target(slot),
        );
        // A sampler's entry only has to exist: its register is fixed by `plain_sampler`.
        options.binding_map.insert(
            ResourceBinding {
                group: 1,
                binding: FIRST_SAMPLER_BINDING + slot,
            },
            hlsl_target(slot),
        );
    }
    options
        .sampler_buffer_binding_map
        .insert(hlsl::SamplerIndexBufferKey { group: 1 }, hlsl_target(0));
    let mut text = String::new();
    hlsl::Writer::new(&mut text, &options, &hlsl::PipelineOptions::default())
        .write(&module, &info, None)
        .map_err(|e| format!("HLSL: {e}"))?;
    Ok(ModelShaders {
        glsl150,
        gles300,
        points150,
        points_es300,
        hlsl: plain_sampler(&text)?,
    })
}

impl GlslProgram {
    /// The Rust constants of this program, named `<prefix>_ATTRIBUTES`, `<prefix>_BLOCKS` and
    /// `<prefix>_SAMPLERS` (the sampler uniforms in slot order).
    pub fn rust_constants(&self, prefix: &str) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "pub const {prefix}_ATTRIBUTES: &[(&str, u32)] = &[\n"
        ));
        for (name, location) in &self.attributes {
            out.push_str(&format!("    ({name:?}, {location}),\n"));
        }
        out.push_str("];\n");
        out.push_str(&format!("pub const {prefix}_BLOCKS: &[(&str, u32)] = &[\n"));
        for (name, group) in &self.blocks {
            out.push_str(&format!("    ({name:?}, {group}),\n"));
        }
        out.push_str("];\n");
        out.push_str(&format!("pub const {prefix}_SAMPLERS: &[&str] = &[\n"));
        for (name, _, _) in &self.samplers {
            out.push_str(&format!("    {name:?},\n"));
        }
        out.push_str("];\n");
        out
    }
}
