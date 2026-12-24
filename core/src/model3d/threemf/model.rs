//! One 3MF model part (`3D/3dmodel.model` or a production part) read straight into arrays:
//! objects with meshes or components, the property resources (materials, colours, textures) and
//! the build items. Mesh text is parsed with `scan`, one pass, no tree.

use std::collections::HashMap;

use rayon::prelude::*;

use super::super::error::ModelError;
use super::super::mesh::{MAX_INDICES, MAX_VERTICES};
use super::super::scan::{parse_f32, parse_i64};
use super::xml::{Event, Tag, Xml, text};

/// Elements nested deeper than this are refused.
const MAX_DEPTH: usize = 64;
/// Objects, resources and items of one part.
const MAX_ITEMS: usize = 1 << 20;

pub(super) const NONE: u32 = u32::MAX;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ns {
    Core,
    Material,
    Production,
    Other(Ext),
    Unknown,
}

/// Extensions whose content is left out.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Ext {
    BeamLattice,
    Slice,
    Volumetric,
    Other,
}

impl Ext {
    pub fn name(self) -> &'static str {
        match self {
            Ext::BeamLattice => "beam lattices",
            Ext::Slice => "slices",
            Ext::Volumetric => "volumetric data",
            Ext::Other => "extensions",
        }
    }
}

fn ns_of(uri: &str) -> Ns {
    let Some(rest) = uri.split("3dmanufacturing/").nth(1) else {
        return Ns::Unknown;
    };
    match rest.split('/').next().unwrap_or("") {
        "core" => Ns::Core,
        "material" => Ns::Material,
        "production" => Ns::Production,
        "beamlattice" => Ns::Other(Ext::BeamLattice),
        "slice" => Ns::Other(Ext::Slice),
        "volumetric" => Ns::Other(Ext::Volumetric),
        _ => Ns::Other(Ext::Other),
    }
}

/// The namespace prefixes in force.
#[derive(Default)]
struct Prefixes {
    /// (prefix, namespace, depth of the element that declared it); the empty prefix is the default.
    list: Vec<(Vec<u8>, Ns, usize)>,
}

impl Prefixes {
    fn declare(&mut self, tag: &Tag, depth: usize) {
        if !tag.declares_namespaces() {
            return;
        }
        for (name, value) in tag.attributes() {
            let prefix = if name == b"xmlns" {
                Some(&b""[..])
            } else {
                name.strip_prefix(b"xmlns:")
            };
            if let Some(p) = prefix
                && self.list.len() < 256
            {
                self.list.push((p.to_vec(), ns_of(&text(value)), depth));
            }
        }
    }

    fn leave(&mut self, depth: usize) {
        while self.list.last().is_some_and(|(_, _, d)| *d >= depth) {
            self.list.pop();
        }
    }

    fn lookup(&self, prefix: &[u8]) -> Ns {
        self.list
            .iter()
            .rev()
            .find(|(p, _, _)| p == prefix)
            .map_or(Ns::Unknown, |(_, ns, _)| *ns)
    }
}

/// The namespace and local name of an element or attribute name.
fn split(name: &[u8]) -> (&[u8], &[u8]) {
    match name.iter().position(|&c| c == b':') {
        Some(at) => (&name[..at], &name[at + 1..]),
        None => (&b""[..], name),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    Model,
    Surface,
    /// `other`, `support` and `solidsupport`: geometry slicers do not print and do not show.
    Hidden,
}

#[derive(Default)]
pub(super) struct Mesh {
    pub vertices: Vec<[f32; 3]>,
    /// Three vertex indices per triangle.
    pub indices: Vec<u32>,
    /// Per triangle, only when some triangle names a property (`pid`, `p1`..`p3`).
    pub props: Vec<Prop>,
}

#[derive(Clone, Copy)]
pub(super) struct Prop {
    pub pid: u32,
    pub p: [u32; 3],
}

impl Prop {
    const NONE: Prop = Prop {
        pid: NONE,
        p: [NONE; 3],
    };
}

pub(super) struct Component {
    pub object: u32,
    pub path: Option<String>,
    pub matrix: [f32; 16],
}

pub(super) struct Object {
    pub kind: Kind,
    pub pid: u32,
    pub pindex: u32,
    pub mesh: Option<Mesh>,
    pub components: Vec<Component>,
}

pub(super) struct Item {
    pub object: u32,
    pub path: Option<String>,
    pub matrix: [f32; 16],
}

pub(super) struct TextureGroup {
    pub texture: u32,
    pub coords: Vec<[f32; 2]>,
}

pub(super) struct Texture2d {
    pub path: String,
    pub content_type: String,
    pub wrap: [u8; 2],
}

/// Everything one model part says.
#[derive(Default)]
pub(super) struct Model {
    /// Scale from the part's unit to millimetres.
    pub unit: f32,
    pub objects: HashMap<u32, Object>,
    /// sRGB bytes of each material of a group.
    pub base: HashMap<u32, Vec<[u8; 4]>>,
    pub colors: HashMap<u32, Vec<[u8; 4]>>,
    pub tex_groups: HashMap<u32, TextureGroup>,
    pub tex2d: HashMap<u32, Texture2d>,
    /// The first material of a composite group: (base group, index).
    pub composites: HashMap<u32, (u32, u32)>,
    /// The first layer of every entry of a multi-property group: (group, index).
    pub multi: HashMap<u32, Vec<(u32, u32)>>,
    pub items: Vec<Item>,
    /// Content of extensions that was seen and left out.
    pub ignored: Vec<Ext>,
}

fn bad(message: impl Into<String>) -> ModelError {
    ModelError::malformed(format!("the 3MF model is damaged: {}", message.into()))
}

/// `#RRGGBB` or `#RRGGBBAA` as sRGB bytes.
pub(super) fn parse_color(raw: &[u8]) -> Option<[u8; 4]> {
    let hex = raw.strip_prefix(b"#")?;
    let digit = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let byte = |i: usize| Some(digit(*hex.get(i)?)? << 4 | digit(*hex.get(i + 1)?)?);
    match hex.len() {
        6 => Some([byte(0)?, byte(2)?, byte(4)?, 255]),
        8 => Some([byte(0)?, byte(2)?, byte(4)?, byte(6)?]),
        _ => None,
    }
}

fn unit_scale(raw: &[u8]) -> f32 {
    match &*text(raw) {
        "micron" => 0.001,
        "centimeter" => 10.0,
        "inch" => 25.4,
        "foot" => 304.8,
        "meter" => 1000.0,
        _ => 1.0,
    }
}

/// The 12 numbers of a 3MF `transform` as a column-major 4x4 matrix (the rows of the 3MF matrix
/// are the columns of ours); the identity for anything that does not parse.
pub(super) fn parse_transform(raw: &[u8]) -> [f32; 16] {
    let mut m = super::super::math::IDENTITY;
    let numbers: Vec<f32> = raw
        .split(|c| c.is_ascii_whitespace())
        .filter(|t| !t.is_empty())
        .map_while(parse_f32)
        .collect();
    if numbers.len() == 12 && numbers.iter().all(|v| v.is_finite()) {
        for (row, chunk) in numbers.chunks(3).enumerate() {
            m[row * 4..row * 4 + 3].copy_from_slice(chunk);
        }
    }
    m
}

fn index(raw: &[u8]) -> Option<u32> {
    parse_i64(raw).and_then(|v| u32::try_from(v).ok())
}

/// The elements the reader is inside of (only those it needs to know about).
#[derive(Clone, Copy, PartialEq, Eq)]
enum In {
    Other,
    Object,
    Mesh,
    Vertices,
    Triangles,
    Components,
    Base,
    Color,
    TexGroup,
    Multi,
}

struct Reader {
    model: Model,
    prefixes: Prefixes,
    stack: Vec<In>,
    /// Elements to skip: depth of the foreign start tag being skipped, 0 when none.
    skipping: usize,
    object: Option<(u32, Object)>,
    group: u32,
    group_data: GroupData,
    vertex_total: usize,
    /// Set when a `<vertices>` or `<triangles>` start tag was read: its body can be taken whole.
    bulk: Option<Bulk>,
}

#[derive(Clone, Copy)]
enum Bulk {
    Vertices,
    Triangles,
}

#[derive(Default)]
struct GroupData {
    colors: Vec<[u8; 4]>,
    coords: Vec<[f32; 2]>,
    texture: u32,
    entries: Vec<(u32, u32)>,
    pids: Vec<u32>,
}

pub(super) fn parse(bytes: &[u8]) -> Result<Model, ModelError> {
    let mut xml = Xml::new(bytes);
    let mut r = Reader {
        model: Model {
            unit: 1.0,
            ..Model::default()
        },
        prefixes: Prefixes::default(),
        stack: Vec::new(),
        skipping: 0,
        object: None,
        group: NONE,
        group_data: GroupData::default(),
        vertex_total: 0,
        bulk: None,
    };
    while let Some(event) = xml.next()? {
        match event {
            Event::Start(tag) => {
                r.start(&tag, false)?;
                if let Some(kind) = r.bulk.take()
                    && let Some((body, end)) = xml.block()
                    && r.read_block(kind, body)?
                {
                    xml.advance(end);
                    r.end()?;
                }
            }
            Event::Empty(tag) => r.start(&tag, true)?,
            Event::End => r.end()?,
        }
    }
    Ok(r.model)
}

fn read_vertex(tag: &Tag) -> Result<[f32; 3], ModelError> {
    let mut v = [0f32; 3];
    for (name, value) in tag.attributes() {
        let slot = match name {
            b"x" => 0,
            b"y" => 1,
            b"z" => 2,
            _ => continue,
        };
        v[slot] = parse_f32(value)
            .filter(|f| f.is_finite())
            .ok_or_else(|| bad("a vertex coordinate is not a number"))?;
    }
    Ok(v)
}

/// The vertex indices, the property indices and the property group of a `<triangle>`.
fn read_triangle(tag: &Tag) -> Result<([u32; 3], [u32; 3], u32), ModelError> {
    let (mut v, mut p, mut pid) = ([NONE; 3], [NONE; 3], NONE);
    for (name, value) in tag.attributes() {
        let (slot, target): (usize, &mut [u32; 3]) = match name {
            b"v1" => (0, &mut v),
            b"v2" => (1, &mut v),
            b"v3" => (2, &mut v),
            b"p1" => (0, &mut p),
            b"p2" => (1, &mut p),
            b"p3" => (2, &mut p),
            b"pid" => {
                pid = index(value).unwrap_or(NONE);
                continue;
            }
            _ => continue,
        };
        target[slot] = index(value).ok_or_else(|| bad("a triangle index is not a number"))?;
    }
    if v.contains(&NONE) {
        return Err(bad("a triangle misses a vertex"));
    }
    Ok((v, p, pid))
}

/// Adds a triangle to a mesh whose properties are kept lazily: the list exists once some triangle
/// names a property, and the triangles before that one have none.
fn push_triangle(mesh: &mut Mesh, v: [u32; 3], mut p: [u32; 3], pid: u32) {
    if pid != NONE || p[0] != NONE {
        mesh.props.resize(mesh.indices.len() / 3, Prop::NONE);
        if p[0] != NONE {
            p[1] = if p[1] == NONE { p[0] } else { p[1] };
            p[2] = if p[2] == NONE { p[0] } else { p[2] };
        }
        mesh.props.push(Prop { pid, p });
    } else if !mesh.props.is_empty() {
        mesh.props.push(Prop::NONE);
    }
    mesh.indices.extend_from_slice(&v);
}

enum Chunk {
    /// The text holds something other than plain element tags: read it tag by tag instead.
    Other,
    Bad(ModelError),
}

/// A body as pieces that start at a tag, about equal in size, for as many threads as there are.
fn split_block(body: &[u8]) -> Vec<&[u8]> {
    const SMALL: usize = 1 << 18;
    let wanted = if body.len() < SMALL {
        1
    } else {
        rayon::current_num_threads() * 4
    };
    let mut pieces = Vec::with_capacity(wanted);
    let mut from = 0;
    for k in 1..wanted {
        let target = (body.len() / wanted * k).max(from);
        let Some(p) = body[target..].iter().position(|&c| c == b'<') else {
            break;
        };
        if target + p > from {
            pieces.push(&body[from..target + p]);
            from = target + p;
        }
    }
    pieces.push(&body[from..]);
    pieces
}

fn vertex_chunk(text: &[u8]) -> Result<Vec<[f32; 3]>, Chunk> {
    let mut out = Vec::with_capacity(text.len() / 28 + 1);
    let mut xml = Xml::new(text);
    while let Some(event) = xml.next().map_err(Chunk::Bad)? {
        let Event::Empty(tag) = event else {
            return Err(Chunk::Other);
        };
        out.push(read_vertex(&tag).map_err(Chunk::Bad)?);
    }
    Ok(out)
}

fn triangle_chunk(text: &[u8]) -> Result<(Vec<u32>, Option<Vec<Prop>>), Chunk> {
    let mut mesh = Mesh::default();
    mesh.indices.reserve(text.len() / 16 + 3);
    let mut xml = Xml::new(text);
    while let Some(event) = xml.next().map_err(Chunk::Bad)? {
        let Event::Empty(tag) = event else {
            return Err(Chunk::Other);
        };
        let (v, p, pid) = read_triangle(&tag).map_err(Chunk::Bad)?;
        push_triangle(&mut mesh, v, p, pid);
    }
    let props = (!mesh.props.is_empty()).then_some(mesh.props);
    Ok((mesh.indices, props))
}

impl Reader {
    fn start(&mut self, tag: &Tag, empty: bool) -> Result<(), ModelError> {
        let depth = self.stack.len() + 1;
        if self.skipping > 0 {
            if !empty {
                self.skipping += 1;
            }
            return Ok(());
        }
        if depth > MAX_DEPTH {
            return Err(bad("elements are nested too deeply"));
        }
        // Namespaces declared by an empty element end with it.
        self.prefixes.declare(tag, depth);
        let (prefix, local) = split(tag.name);
        let ns = self.prefixes.lookup(prefix);
        let here = match ns {
            Ns::Other(ext) => {
                if !self.model.ignored.contains(&ext) {
                    self.model.ignored.push(ext);
                }
                if !empty {
                    self.skipping = 1;
                }
                self.prefixes.leave(depth);
                return Ok(());
            }
            Ns::Core => self.core(local, tag, empty)?,
            Ns::Material => self.material(local, tag)?,
            Ns::Production | Ns::Unknown => In::Other,
        };
        if empty {
            self.close(here)?;
            self.prefixes.leave(depth);
        } else {
            self.stack.push(here);
        }
        Ok(())
    }

    fn end(&mut self) -> Result<(), ModelError> {
        if self.skipping > 0 {
            self.skipping -= 1;
            return Ok(());
        }
        let depth = self.stack.len();
        let Some(here) = self.stack.pop() else {
            return Err(bad("an end tag has no start tag"));
        };
        self.close(here)?;
        self.prefixes.leave(depth);
        Ok(())
    }

    /// What closing an element finishes.
    fn close(&mut self, here: In) -> Result<(), ModelError> {
        match here {
            In::Object => {
                if let Some((id, object)) = self.object.take() {
                    if self.model.objects.len() >= MAX_ITEMS {
                        return Err(bad("too many objects"));
                    }
                    self.model.objects.entry(id).or_insert(object);
                }
            }
            In::Base => {
                let colors = std::mem::take(&mut self.group_data.colors);
                self.model.base.insert(self.group, colors);
            }
            In::Color => {
                let colors = std::mem::take(&mut self.group_data.colors);
                self.model.colors.insert(self.group, colors);
            }
            In::TexGroup => {
                let coords = std::mem::take(&mut self.group_data.coords);
                self.model.tex_groups.insert(
                    self.group,
                    TextureGroup {
                        texture: self.group_data.texture,
                        coords,
                    },
                );
            }
            In::Multi => {
                let entries = std::mem::take(&mut self.group_data.entries);
                self.model.multi.insert(self.group, entries);
            }
            _ => {}
        }
        Ok(())
    }

    fn in_object(&mut self) -> Option<&mut Object> {
        self.object.as_mut().map(|(_, o)| o)
    }

    fn core(&mut self, local: &[u8], tag: &Tag, empty: bool) -> Result<In, ModelError> {
        Ok(match local {
            b"model" => {
                if let Some(unit) = tag.get(b"unit") {
                    self.model.unit = unit_scale(unit);
                }
                In::Other
            }
            b"object" => {
                let id = tag
                    .get(b"id")
                    .and_then(index)
                    .ok_or_else(|| bad("an object has no id"))?;
                let kind = match tag.get(b"type") {
                    Some(b"other" | b"support" | b"solidsupport") => Kind::Hidden,
                    Some(b"surface") => Kind::Surface,
                    _ => Kind::Model,
                };
                self.object = Some((
                    id,
                    Object {
                        kind,
                        pid: tag.get(b"pid").and_then(index).unwrap_or(NONE),
                        pindex: tag.get(b"pindex").and_then(index).unwrap_or(0),
                        mesh: None,
                        components: Vec::new(),
                    },
                ));
                In::Object
            }
            b"mesh" if self.object.is_some() => {
                if let Some(o) = self.in_object() {
                    o.mesh = Some(Mesh::default());
                }
                In::Mesh
            }
            b"vertices" => {
                self.bulk = (!empty).then_some(Bulk::Vertices);
                In::Vertices
            }
            b"vertex" if self.stack.last() == Some(&In::Vertices) => {
                self.vertex(tag)?;
                In::Other
            }
            b"triangles" => {
                self.bulk = (!empty).then_some(Bulk::Triangles);
                In::Triangles
            }
            b"triangle" if self.stack.last() == Some(&In::Triangles) => {
                self.triangle(tag)?;
                In::Other
            }
            b"components" => In::Components,
            b"component" if self.stack.last() == Some(&In::Components) => {
                let component = Component {
                    object: tag
                        .get(b"objectid")
                        .and_then(index)
                        .ok_or_else(|| bad("a component has no objectid"))?,
                    path: self.path_of(tag),
                    matrix: tag
                        .get(b"transform")
                        .map_or(super::super::math::IDENTITY, parse_transform),
                };
                if let Some(o) = self.in_object() {
                    if o.components.len() >= MAX_ITEMS {
                        return Err(bad("too many components"));
                    }
                    o.components.push(component);
                }
                In::Other
            }
            b"item" => {
                let item = Item {
                    object: tag
                        .get(b"objectid")
                        .and_then(index)
                        .ok_or_else(|| bad("an item has no objectid"))?,
                    path: self.path_of(tag),
                    matrix: tag
                        .get(b"transform")
                        .map_or(super::super::math::IDENTITY, parse_transform),
                };
                if self.model.items.len() >= MAX_ITEMS {
                    return Err(bad("too many build items"));
                }
                self.model.items.push(item);
                In::Other
            }
            // Base materials belong to the core namespace.
            b"basematerials" => {
                self.group = tag
                    .get(b"id")
                    .and_then(index)
                    .ok_or_else(|| bad("a resource has no id"))?;
                self.group_data = GroupData::default();
                In::Base
            }
            b"base" if self.stack.last() == Some(&In::Base) => {
                let color = tag
                    .get(b"displaycolor")
                    .and_then(parse_color)
                    .unwrap_or([255; 4]);
                self.group_data.colors.push(color);
                In::Other
            }
            _ => In::Other,
        })
    }

    /// The production extension's `p:path` of a component or item, as the package key.
    fn path_of(&self, tag: &Tag) -> Option<String> {
        tag.attributes().find_map(|(name, value)| {
            let (prefix, local) = split(name);
            (local == b"path" && self.prefixes.lookup(prefix) == Ns::Production)
                .then(|| super::zip::key(&text(value)))
        })
    }

    fn vertex(&mut self, tag: &Tag) -> Result<(), ModelError> {
        let v = read_vertex(tag)?;
        self.vertex_total += 1;
        if self.vertex_total > MAX_VERTICES {
            return Err(bad("the model has too many vertices"));
        }
        if let Some(mesh) = self.in_object().and_then(|o| o.mesh.as_mut()) {
            mesh.vertices.push(v);
        }
        Ok(())
    }

    fn triangle(&mut self, tag: &Tag) -> Result<(), ModelError> {
        let (v, p, pid) = read_triangle(tag)?;
        let Some(mesh) = self.in_object().and_then(|o| o.mesh.as_mut()) else {
            return Ok(());
        };
        if mesh.indices.len() + 3 > MAX_INDICES {
            return Err(bad("the model has too many triangles"));
        }
        push_triangle(mesh, v, p, pid);
        Ok(())
    }

    /// Reads the whole body of a `<vertices>` or `<triangles>` element, in chunks on all cores.
    /// `false` when the body holds anything but plain element tags; nothing was changed then and
    /// the caller reads it tag by tag.
    fn read_block(&mut self, kind: Bulk, body: &[u8]) -> Result<bool, ModelError> {
        let pieces = split_block(body);
        match kind {
            Bulk::Vertices => {
                let parts: Vec<_> = pieces.par_iter().map(|c| vertex_chunk(c)).collect();
                let mut all = Vec::with_capacity(parts.iter().flatten().map(Vec::len).sum());
                for part in parts {
                    match part {
                        Ok(v) => all.extend(v),
                        Err(Chunk::Other) => return Ok(false),
                        Err(Chunk::Bad(e)) => return Err(e),
                    }
                }
                if self.vertex_total + all.len() > MAX_VERTICES {
                    return Err(bad("the model has too many vertices"));
                }
                self.vertex_total += all.len();
                if let Some(mesh) = self.in_object().and_then(|o| o.mesh.as_mut()) {
                    mesh.vertices.extend(all);
                }
            }
            Bulk::Triangles => {
                let parts: Vec<_> = pieces.par_iter().map(|c| triangle_chunk(c)).collect();
                let mut indices = Vec::new();
                let mut props: Vec<Option<Vec<Prop>>> = Vec::new();
                for part in parts {
                    match part {
                        Ok((i, p)) => {
                            indices.push(i);
                            props.push(p);
                        }
                        Err(Chunk::Other) => return Ok(false),
                        Err(Chunk::Bad(e)) => return Err(e),
                    }
                }
                let Some(mesh) = self.in_object().and_then(|o| o.mesh.as_mut()) else {
                    return Ok(true);
                };
                let added: usize = indices.iter().map(Vec::len).sum();
                if mesh.indices.len() + added > MAX_INDICES {
                    return Err(bad("the model has too many triangles"));
                }
                let any = props.iter().any(Option::is_some) || !mesh.props.is_empty();
                if any {
                    mesh.props.resize(mesh.indices.len() / 3, Prop::NONE);
                }
                mesh.indices.reserve(added);
                for (i, p) in indices.into_iter().zip(props) {
                    if any {
                        match p {
                            Some(p) => mesh.props.extend(p),
                            None => mesh
                                .props
                                .extend(std::iter::repeat_n(Prop::NONE, i.len() / 3)),
                        }
                    }
                    mesh.indices.extend(i);
                }
            }
        }
        Ok(true)
    }

    fn material(&mut self, local: &[u8], tag: &Tag) -> Result<In, ModelError> {
        let id = || {
            tag.get(b"id")
                .and_then(index)
                .ok_or_else(|| bad("a resource has no id"))
        };
        Ok(match local {
            b"colorgroup" => {
                self.group = id()?;
                self.group_data = GroupData::default();
                In::Color
            }
            b"color" if self.stack.last() == Some(&In::Color) => {
                let color = tag.get(b"color").and_then(parse_color).unwrap_or([255; 4]);
                self.group_data.colors.push(color);
                In::Other
            }
            b"texture2d" => {
                let path = tag
                    .get(b"path")
                    .map(|p| super::zip::key(&text(p)))
                    .unwrap_or_default();
                let wrap = |name: &[u8]| match tag.get(name) {
                    Some(b"clamp") => 1,
                    Some(b"mirror") => 2,
                    _ => 0,
                };
                let texture = Texture2d {
                    path,
                    content_type: tag
                        .get(b"contenttype")
                        .map(|c| text(c).into_owned())
                        .unwrap_or_default(),
                    wrap: [wrap(b"tilestyleu"), wrap(b"tilestylev")],
                };
                self.model.tex2d.insert(id()?, texture);
                In::Other
            }
            b"texture2dgroup" => {
                self.group = id()?;
                self.group_data = GroupData {
                    texture: tag.get(b"texid").and_then(index).unwrap_or(NONE),
                    ..GroupData::default()
                };
                In::TexGroup
            }
            b"tex2coord" if self.stack.last() == Some(&In::TexGroup) => {
                let coord = |name: &[u8]| {
                    tag.get(name)
                        .and_then(parse_f32)
                        .filter(|v| v.is_finite())
                        .unwrap_or(0.0)
                };
                self.group_data.coords.push([coord(b"u"), coord(b"v")]);
                In::Other
            }
            b"compositematerials" => {
                // The first material of the mix stands for it.
                let first = tag
                    .get(b"matindices")
                    .and_then(|p| p.split(|c| c.is_ascii_whitespace()).find_map(index))
                    .unwrap_or(0);
                let matid = tag.get(b"matid").and_then(index).unwrap_or(NONE);
                self.model.composites.insert(id()?, (matid, first));
                In::Other
            }
            b"multiproperties" => {
                self.group = id()?;
                self.group_data = GroupData {
                    pids: tag
                        .get(b"pids")
                        .map(|p| {
                            p.split(|c| c.is_ascii_whitespace())
                                .filter_map(index)
                                .collect()
                        })
                        .unwrap_or_default(),
                    ..GroupData::default()
                };
                In::Multi
            }
            b"multi" if self.stack.last() == Some(&In::Multi) => {
                let first_pid = self.group_data.pids.first().copied().unwrap_or(NONE);
                let first_index = tag
                    .get(b"pindices")
                    .and_then(|p| p.split(|c| c.is_ascii_whitespace()).find_map(index))
                    .unwrap_or(0);
                self.group_data.entries.push((first_pid, first_index));
                In::Other
            }
            _ => In::Other,
        })
    }
}
