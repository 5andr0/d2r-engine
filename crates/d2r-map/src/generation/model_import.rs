//! 908 model import stage: original `.model` (GR2) -> source model catalog entries.
//!
//! Rust port of the offline from_window_sources model import chain
//! (`import_region_models.py` running the recipe exporter, and
//! `audit_region_models.py` collecting the material / raw-vertex inventory). The
//! behaviour was specified from the retained outputs (`region-models/asset.json`,
//! `mesh.bin`, `model-audit/*`) and is verified byte-equal against them for the
//! region-5 recipe (`tests/generation_model_import.rs`). GR2 containers are read
//! with the independent `d2r_assets::gr2` reader; no Granny code runs.
//!
//! Per model ([`import_model`]), in original mesh order, meshes with vertices and a
//! topology become one part per topology group (one implicit group when none):
//! * positions = declared position lanes 0..3 times the mesh `ExtendedData.VertexScale`
//!   (f32 product, default 1); normals = normal lanes 0..3; uvs = `TextureCoordinates0`.
//!   Every part repeats the whole vertex list; indices are the group's slice (not rebased).
//! * render layer = mesh `ExtendedData.meshRenderLayer` (default 1).
//! * material maps = the group material's `Maps` entries whose `Map.Texture.FromFileName`
//!   is non-empty, by `Usage` (a later equal usage replaces the value in place).
//! * albedo source = the first map whose usage contains diffuse/albedo/basecolor
//!   (ASCII case-insensitive), else the material's own texture; parts without one are
//!   classified Plain / Biome (`BiomeTexture`) / Water / Blood / Unknown.
//! * inventory: every mesh's bound materials with `ExtendedData.technique`, the root
//!   `ExtendedData.modelType`, and the exact declared vertex rows of every mesh.
//!
//! [`RecipeExport`] reproduces the exporter's `mesh.bin` (parts in recipe order:
//! positions, normals, uvs as f32 then indices as u32) and `asset.json` text. The
//! exporter's preview PNG files are not produced (no consumer; only their names,
//! `sha256(lower source)[..20].png`, and preview sizes appear in `asset.json`).
//! AUTHORED (host exporter, not original game code): the part/field layout, the
//! preview naming and the 1024 preview mip rule. Skinning streams are not exported
//! (environment recipes carry no skeleton).
use d2r_assets::gr2::{ARRAY_LIMIT, Field, Node, Reader};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct ImportError(pub String);
impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for ImportError {}
pub type Result<T> = std::result::Result<T, ImportError>;
fn err<T>(m: impl Into<String>) -> Result<T> {
    Err(ImportError(m.into()))
}
fn g<T>(r: d2r_assets::Result<T>) -> Result<T> {
    r.map_err(|e| ImportError(e.to_string()))
}

/// Part surface class (exporter `surface` text).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    Textured,
    Plain,
    Biome,
    Water,
    Blood,
    Unknown,
}
impl Surface {
    pub fn name(self) -> &'static str {
        match self {
            Surface::Textured => "Textured",
            Surface::Plain => "Plain",
            Surface::Biome => "Biome",
            Surface::Water => "Water",
            Surface::Blood => "Blood",
            Surface::Unknown => "Unknown",
        }
    }
}

/// One exported part (mesh x topology group).
#[derive(Clone, Debug)]
pub struct ImportedPart {
    pub name: String,
    pub render_layer: u32,
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    pub uvs: Vec<f32>,
    pub indices: Vec<u32>,
    /// `(usage, path)` in first-insertion order.
    pub material_maps: Vec<(String, String)>,
    pub texture_source: Option<String>,
    pub surface: Surface,
    pub surface_detail: Option<String>,
    /// The topology group of this part: `(MaterialIndex, TriFirst, TriCount)`
    /// as stored in the original mesh (`(0, 0, all)` for the implicit group).
    pub group: (i64, i64, i64),
    /// Index into [`ImportedModel::materials`] of the material this group
    /// binds (`mesh.MaterialBindings[MaterialIndex]`); `None` when the index is outside
    /// the bindings (the part then has no material, as `material_maps` already assumes).
    pub material_row: Option<usize>,
    /// Index of this part's mesh in [`ImportedModel::raw`] (one entry per original mesh,
    /// in mesh order). Several meshes of one model may share a name, so the name alone does not
    /// identify the vertex block.
    pub raw_mesh: usize,
}

/// A material bound to a mesh (inventory row).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedMaterial {
    pub mesh: String,
    pub material: Option<String>,
    pub technique: Option<String>,
    /// The material's 16-byte scalar block as the original loader leaves it
    /// (copied unchanged per draw to PS b4): see [`scalar_block`].
    pub scalar_block: [u32; 4],
    /// parts 2b: raw 32 bits of the AlphaThresholdMaterial pass constant (root key 21 =
    /// PS b4, read by the alpha-test programs as `cb4[0].x`): see [`alpha_threshold_constant`].
    /// Only the AlphaThresholdMaterial technique consumes it.
    pub alpha_threshold: u32,
    /// parts 2d: the material's `Maps` in original order, as (`Usage`, `Map.Texture.FromFileName`).
    /// `None` when the map, its texture or its file name is absent. See [`ImportedMaterial::map_binding`].
    pub maps: Vec<(String, Option<String>)>,
    /// parts 2f: the GrungeMaterial constructor's two material fields (see [`GrungeFields`]).
    pub grunge: GrungeFields,
    /// grass_clutter: first byte of `ExtendedData.AlphaThresholdEnabled` (None when absent). The
    /// Clutter constructor picks `foliage_p` for 1 and `models_p` for 0 (STATIC).
    pub alpha_threshold_enabled: Option<u8>,
}

/// parts 2f (STATIC): the GrungeMaterial constructor reads
/// `ExtendedData.IsDoubleSided` (first byte; 0 when absent) and `ExtendedData.AlphaIntensity` (a raw
/// 4-byte float; absent = a game constant, not read here, so `None`). It passes
/// AlphaIntensity unchanged as the key-21 constant of its single pass (PS b4.x, the albedo alpha
/// multiplier of ps_grunge_p) and IsDoubleSided as the pass's cull selector.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GrungeFields {
    pub is_double_sided: u8,
    pub alpha_intensity: Option<u32>,
}

fn grunge_fields(r: &mut Reader, ext: Option<Node>) -> Result<GrungeFields> {
    let mut out = GrungeFields::default();
    let Some(e) = ext else { return Ok(out) };
    if let Some(f) = opt_field(r, e, "IsDoubleSided")? {
        out.is_double_sided = g(r.bytes(f.data, 1))?[0];
    }
    if let Some(f) = opt_field(r, e, "AlphaIntensity")? {
        out.alpha_intensity = Some(u32::from_le_bytes(g(r.bytes(f.data, 4))?.try_into().expect("4 bytes")));
    }
    Ok(out)
}

/// parts 2d (STATIC): the texture the original binds for a
/// requested map name when the material does not list that name.
pub const MISSING_MAP_TEXTURE: &str = "data/hd/global/textures/black4x4_alb.texture";

/// How the original material texture helper resolves one requested map name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapBinding<'a> {
    /// The first `Maps` entry with this exact `Usage` names this file.
    File(&'a str),
    /// No entry has this `Usage`: the helper loads [`MISSING_MAP_TEXTURE`].
    Missing,
    /// The first entry with this `Usage` has no map, texture or file name: the helper fails and the
    /// material constructor registers no pass, so the part is not drawn.
    Refused,
}

impl ImportedMaterial {
    /// parts 2d (STATIC): the original helper takes the first `Maps` entry whose `Usage` equals
    /// the requested name (byte comparison). A missing name loads [`MISSING_MAP_TEXTURE`]; an entry
    /// whose map, texture or file name is absent or empty fails the whole material.
    pub fn map_binding(&self, usage: &str) -> MapBinding<'_> {
        match self.maps.iter().find(|(u, _)| u == usage) {
            None => MapBinding::Missing,
            Some((_, Some(f))) if !f.is_empty() => MapBinding::File(f),
            Some(_) => MapBinding::Refused,
        }
    }
}

/// parts 2b (STATIC): the AlphaThresholdMaterial
/// constructor reads `ExtendedData.AlphaThreshold` as a raw 4-byte float when present, otherwise
/// it takes the constant 0.5 (the same default as the Foliage constructor), and
/// appends it unchanged (no scaling, no Environment Detail dependence) as the key-21 constant
/// callback of every pass it registers. The callback writes the 4 bytes after the per-draw
/// scalar-block bind of the same key, so for this technique `cb4[0].x` is this value.
pub const ALPHA_THRESHOLD_DEFAULT: f32 = 0.5;
fn alpha_threshold_constant(r: &mut Reader, ext: Option<Node>) -> Result<u32> {
    if let Some(e) = ext
        && let Some(f) = opt_field(r, e, "AlphaThreshold")?
    {
        return Ok(u32::from_le_bytes(g(r.bytes(f.data, 4))?.try_into().expect("4 bytes")));
    }
    Ok(ALPHA_THRESHOLD_DEFAULT.to_bits())
}

/// A fresh material's scalar block is
/// zero (initializer), then the scalar loader reads `ExtendedData` by name:
/// - `EmissiveIntensity` present: word 3 = its raw 32 bits;
/// - `PrimaryAlphaThresholdEnabled` / `SecondaryAlphaThresholdEnabled` /
///   `MaterialThresholdEnabled` present with a nonzero first byte, and the value field present:
///   word 0 / 1 / 2 = the raw 32 bits of `PrimaryAlphaThreshold` / `SecondaryAlphaThreshold` /
///   `MaterialThreshold`;
/// - any other case keeps the zero word.
///
/// The per-draw upload copies the 16 bytes unchanged. The models_p key0 PS reads only word 3,
/// as `emissive = albedo * (1 - ORM.a) * w`.
fn scalar_block(r: &mut Reader, ext: Option<Node>) -> Result<[u32; 4]> {
    let mut block = [0u32; 4];
    let Some(e) = ext else { return Ok(block) };
    let raw = |r: &mut Reader, name: &str| -> Result<Option<[u8; 4]>> {
        match opt_field(r, e, name)? {
            Some(f) => Ok(Some(g(r.bytes(f.data, 4))?.try_into().expect("4 bytes"))),
            None => Ok(None),
        }
    };
    if let Some(b) = raw(r, "EmissiveIntensity")? {
        block[3] = u32::from_le_bytes(b);
    }
    for (i, (gate, value)) in [
        ("PrimaryAlphaThresholdEnabled", "PrimaryAlphaThreshold"),
        ("SecondaryAlphaThresholdEnabled", "SecondaryAlphaThreshold"),
        ("MaterialThresholdEnabled", "MaterialThreshold"),
    ]
    .into_iter()
    .enumerate()
    {
        let on = match opt_field(r, e, gate)? {
            Some(f) => g(r.bytes(f.data, 1))?[0] != 0,
            None => false,
        };
        if on && let Some(b) = raw(r, value)? {
            block[i] = u32::from_le_bytes(b);
        }
    }
    Ok(block)
}

/// Declared vertex field (GR2 member) of a raw vertex block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawField {
    pub name: String,
    pub kind: u32,
    pub array: u32,
    pub offset: u32,
    pub size: u32,
}

/// Exact declared vertex rows of one mesh.
#[derive(Clone, Debug)]
pub struct RawBlock {
    pub count: u32,
    pub stride: u32,
    pub fields: Vec<RawField>,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct ImportedRawMesh {
    pub name: String,
    pub vertices: Option<RawBlock>,
}

/// Every catalog product of one original model.
#[derive(Clone, Debug)]
pub struct ImportedModel {
    /// Lower-case original path (`data/...`).
    pub source: String,
    /// SHA-256 of the original `.model` bytes, for the offline recipe exporter only. deps 1209
    /// lh-srcid (user decision 2026-12-09: no hashing on load): [`import_model`] leaves it `None`
    /// (3.7-7.8 MiB hashed per stage load before); [`import_model_hashed`] or
    /// [`ImportedModel::with_source_sha256`] fill it.
    pub source_sha256: Option<[u8; 32]>,
    pub parts: Vec<ImportedPart>,
    pub materials: Vec<ImportedMaterial>,
    pub model_type: Option<i64>,
    pub raw: Vec<ImportedRawMesh>,
    /// Every texture path the bound materials reference (own texture and maps,
    /// recursively), `\` -> `/`, sorted ASCII case-insensitively, de-duplicated.
    pub texture_refs: Vec<String>,
}

/// Field offsets of one part inside a mesh buffer: (offset bytes, element count).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartLayout {
    pub positions: (usize, usize),
    pub normals: (usize, usize),
    pub uvs: (usize, usize),
    pub indices: (usize, usize),
}

fn opt_field(r: &mut Reader, n: Node, name: &str) -> Result<Option<Field>> {
    if !n.data.valid() || !n.type_ref.valid() {
        return Ok(None);
    }
    if !g(r.has(n, name))? {
        return Ok(None);
    }
    Ok(Some(g(r.find(n, name))?))
}
/// Referenced/inline/variant struct, `None` for a null reference or absent member.
fn opt_object(r: &mut Reader, n: Node, name: &str) -> Result<Option<Node>> {
    let Some(f) = opt_field(r, n, name)? else { return Ok(None) };
    let o = g(r.object(f))?;
    Ok((o.data.valid() && o.type_ref.valid()).then_some(o))
}
fn opt_array(r: &mut Reader, n: Node, name: &str) -> Result<Vec<Node>> {
    match opt_field(r, n, name)? {
        Some(f) => g(r.array(f)),
        None => Ok(vec![]),
    }
}
fn opt_string(r: &mut Reader, n: Node, name: &str) -> Result<Option<String>> {
    let Some(f) = opt_field(r, n, name)? else { return Ok(None) };
    if f.member.kind != 8 {
        return Ok(None);
    }
    let p = g(r.pointer(f.data))?;
    if !p.valid() {
        return Ok(None);
    }
    Ok(Some(g(r.text(p))?))
}
fn opt_int(r: &mut Reader, n: Node, name: &str) -> Result<Option<i64>> {
    let Some(f) = opt_field(r, n, name)? else { return Ok(None) };
    Ok(Some(match f.member.kind {
        19 => g(r.int(f.data))? as i32 as i64,
        20 => g(r.int(f.data))? as i64,
        _ => g(r.number(f, 0))? as i64,
    }))
}

/// The raw mesh already owns the original rows in topology order. Resolve a declaration
/// once per mesh and use its exact GR2 representation for every vertex.
fn attribute<const N: usize>(block: &RawBlock, name: &str) -> Result<Vec<f32>> {
    let count = block.count as usize * N;
    let Some(field) = block.fields.iter().find(|field| field.name == name) else {
        return Ok(vec![0.0; count]);
    };
    if block.stride == 0 { return err("GR2 nonnumeric field"); }
    let start = field.offset as usize;
    let end = start + field.size as usize;
    let mut values = Vec::with_capacity(count);
    for row in block.bytes.chunks_exact(block.stride as usize) {
        let lanes = g(d2r_assets::vertex::attribute_lanes::<N>(field.kind, &row[start..end]))?;
        values.extend_from_slice(&lanes);
    }
    Ok(values)
}

fn texture_file(r: &mut Reader, material: Node) -> Result<Option<String>> {
    match opt_object(r, material, "Texture")? {
        Some(t) => opt_string(r, t, "FromFileName"),
        None => Ok(None),
    }
}

struct MapEntry {
    usage: String,
    map: Option<Node>,
}
fn maps_of(r: &mut Reader, material: Option<Node>) -> Result<Vec<MapEntry>> {
    let Some(m) = material else { return Ok(vec![]) };
    let mut out = Vec::new();
    for e in opt_array(r, m, "Maps")? {
        let usage = opt_string(r, e, "Usage")?.unwrap_or_default();
        let map = opt_object(r, e, "Map")?;
        out.push(MapEntry { usage, map });
    }
    Ok(out)
}

fn contains_ci(h: &str, n: &str) -> bool {
    h.to_ascii_lowercase().contains(&n.to_ascii_lowercase())
}

fn collect_textures(r: &mut Reader, m: Node, out: &mut Vec<String>, seen: &mut BTreeSet<(u32, u32)>, depth: u32) -> Result<()> {
    if depth > 16 || !seen.insert((m.data.section, m.data.offset)) {
        return Ok(());
    }
    if let Some(p) = texture_file(r, m)?.filter(|p| !p.is_empty()) {
        out.push(p.replace('\\', "/"));
    }
    for e in maps_of(r, Some(m))? {
        if let Some(c) = e.map {
            collect_textures(r, c, out, seen, depth + 1)?;
        }
    }
    Ok(())
}

/// parts technique index: for every mesh of an original model, its name and the
/// `ExtendedData.technique` of each `MaterialBindings[i].Material` (`None` for a binding without
/// material or technique), in the order [`import_model`] gives its material rows. Reads only
/// these nodes; no vertex, topology or texture data is decoded.
pub fn binding_techniques(bytes: &[u8]) -> Result<Vec<(String, Vec<Option<String>>)>> {
    binding_rows(&mut g(Reader::new(bytes))?)
}

fn binding_rows(r: &mut Reader) -> Result<Vec<(String, Vec<Option<String>>)>> {
    let root = r.root();
    let mut out = Vec::new();
    for mesh in opt_array(r, root, "Meshes")? {
        let name = opt_string(r, mesh, "Name")?.unwrap_or_default();
        let mut techniques = Vec::new();
        for b in opt_array(r, mesh, "MaterialBindings")? {
            let ext = match opt_object(r, b, "Material")? {
                Some(m) => opt_object(r, m, "ExtendedData")?,
                None => None,
            };
            techniques.push(match ext {
                Some(e) => opt_string(r, e, "technique")?,
                None => None,
            });
        }
        out.push((name, techniques));
    }
    Ok(out)
}


/// A positive prefetch may consume this exact source and its decoded sections immediately.
pub(super) struct IndexedModel {
    bytes: Vec<u8>,
    reader: Reader,
}

impl IndexedModel {
    pub(super) fn open(bytes: Vec<u8>) -> Result<Self> {
        let reader = g(Reader::new(&bytes))?;
        Ok(Self { bytes, reader })
    }

    pub(super) fn bindings(&mut self) -> Result<Vec<(String, Vec<Option<String>>)>> {
        binding_rows(&mut self.reader)
    }

    pub(super) fn import(self, path: &str) -> Result<(ImportedModel, Vec<u8>)> {
        let model = import_from_reader(path, self.reader)?;
        Ok((model, self.bytes))
    }
}

/// Import one original model. `source`: its `data/...` path (lower-cased here). The bytes are not
/// hashed ([`ImportedModel::source_sha256`] is `None`); the exporter uses [`import_model_hashed`].
pub fn import_model(source: &str, bytes: &[u8]) -> Result<ImportedModel> {
    import_from_reader(source, g(Reader::new(bytes))?)
}

/// [`import_model`] plus the SHA-256 of `bytes` (offline recipe exporter and inventory checks).
pub fn import_model_hashed(source: &str, bytes: &[u8]) -> Result<ImportedModel> {
    Ok(import_model(source, bytes)?.with_source_sha256(bytes))
}

fn valid_triangles(indices: &[u32], vertices: u32) -> bool {
    indices.len() % 3 == 0 && indices.iter().all(|&index| index < vertices)
}

// Each material part owns eight f32 lanes per vertex. Bound that replication
// across the newly admitted meshes of one model, including their index slices.
const LARGE_PART_BUDGET: usize = 512 * 1024 * 1024;
fn charge_large_parts(remaining: usize, vertices: usize, groups: usize, indices: usize) -> Option<usize> {
    let attributes = vertices.checked_mul(8)?.checked_mul(groups)?;
    remaining.checked_sub(attributes.checked_add(indices)?.checked_mul(4)?)
}

fn import_from_reader(source: &str, mut r: Reader) -> Result<ImportedModel> {
    let source = source.replace('\\', "/").to_ascii_lowercase();
    let root = r.root();
    let meshes = opt_array(&mut r, root, "Meshes")?;
    let mut parts = Vec::new();
    let mut large_part_budget = LARGE_PART_BUDGET;
    let mut materials = Vec::new();
    let mut raw = Vec::new();
    let mut refs = Vec::new();
    let mut seen = BTreeSet::new();
    for mesh in meshes {
        let name = opt_string(&mut r, mesh, "Name")?.unwrap_or_default();
        let first_row = materials.len();
        let bindings: Vec<Option<Node>> = opt_array(&mut r, mesh, "MaterialBindings")?
            .into_iter()
            .map(|b| opt_object(&mut r, b, "Material"))
            .collect::<Result<_>>()?;
        for m in &bindings {
            let ext = match m {
                Some(m) => opt_object(&mut r, *m, "ExtendedData")?,
                None => None,
            };
            materials.push(ImportedMaterial {
                mesh: name.clone(),
                material: match m {
                    Some(m) => opt_string(&mut r, *m, "Name")?,
                    None => None,
                },
                technique: match ext {
                    Some(e) => opt_string(&mut r, e, "technique")?,
                    None => None,
                },
                scalar_block: scalar_block(&mut r, ext)?,
                alpha_threshold: alpha_threshold_constant(&mut r, ext)?,
                grunge: grunge_fields(&mut r, ext)?,
                alpha_threshold_enabled: match ext {
                    Some(e) => match opt_field(&mut r, e, "AlphaThresholdEnabled")? {
                        Some(f) => Some(g(r.bytes(f.data, 1))?[0]),
                        None => None,
                    },
                    None => None,
                },
                maps: {
                    let mut v = Vec::new();
                    for e in maps_of(&mut r, *m)? {
                        let f = match e.map {
                            Some(n) => texture_file(&mut r, n)?,
                            None => None,
                        };
                        v.push((e.usage, f));
                    }
                    v
                },
            });
            if let Some(m) = m {
                collect_textures(&mut r, *m, &mut refs, &mut seen, 0)?;
            }
        }
        let vdata = opt_object(&mut r, mesh, "PrimaryVertexData")?;
        let vertex_field = match vdata {
            Some(v) => opt_field(&mut r, v, "Vertices")?,
            None => None,
        };
        let block = match vertex_field {
            Some(f) => raw_block(&mut r, f)?,
            None => None,
        };
        let raw_mesh = raw.len();
        raw.push(ImportedRawMesh { name: name.clone(), vertices: block });
        let topology = opt_object(&mut r, mesh, "PrimaryTopology")?;
        let Some(topology) = topology else { continue };
        let Some(block) = &raw[raw_mesh].vertices else { continue };
        let mut indices = g(r.topology_indices(topology))?;
        if !valid_triangles(&indices, block.count) {
            return err(format!("{source}: invalid triangle indices in {name}"));
        }
        let ext = opt_object(&mut r, mesh, "ExtendedData")?;
        let (mut scale, mut layer) = (1.0f32, 1u32);
        if let Some(e) = ext {
            if let Some(f) = opt_field(&mut r, e, "VertexScale")? {
                scale = g(r.number(f, 0))?;
            }
            if let Some(v) = opt_int(&mut r, e, "meshRenderLayer")? {
                layer = v as u32;
            }
        }
        if !scale.is_finite() || scale <= 0.0 {
            return err(format!("{source}: invalid vertex scale in {name}"));
        }
        let mut positions = attribute::<3>(block, "Position")?;
        for value in &mut positions {
            *value *= scale;
        }
        if positions.iter().any(|value| !value.is_finite()) {
            return err(format!("{source}: non-finite vertex data in {name}"));
        }
        let normals = attribute::<3>(block, "Normal")?;
        let uvs = attribute::<2>(block, "TextureCoordinates0")?;
        let mut groups = Vec::new();
        for gnode in opt_array(&mut r, topology, "Groups")? {
            let mi = opt_int(&mut r, gnode, "MaterialIndex")?.unwrap_or(0);
            let first = opt_int(&mut r, gnode, "TriFirst")?.unwrap_or(0);
            let count = opt_int(&mut r, gnode, "TriCount")?.unwrap_or(0);
            groups.push((mi, first, count));
        }
        if groups.is_empty() {
            groups.push((0, 0, (indices.len() / 3) as i64));
        }
        let mut attributes = (positions, normals, uvs);
        let group_count = groups.len();
        if indices.len() > ARRAY_LIMIT as usize {
            large_part_budget = charge_large_parts(large_part_budget, block.count as usize, group_count, indices.len())
                .ok_or_else(|| ImportError(format!("{source}: large mesh part byte limit in {name}")))?;
        }
        for (ordinal, (mi, first, count)) in groups.into_iter().enumerate() {
            let (s, c) = (first * 3, count * 3);
            if s < 0 || c < 0 || (s + c) as usize > indices.len() {
                return err(format!("{source}: invalid material triangle range in {name}"));
            }
            let material = if mi >= 0 && (mi as usize) < bindings.len() { bindings[mi as usize] } else { None };
            let maps = maps_of(&mut r, material)?;
            let mut material_maps: Vec<(String, String)> = Vec::new();
            for e in &maps {
                let Some(m) = e.map else { continue };
                let Some(p) = texture_file(&mut r, m)?.filter(|p| !p.is_empty()) else { continue };
                match material_maps.iter_mut().find(|(u, _)| *u == e.usage) {
                    Some(slot) => slot.1 = p,
                    None => material_maps.push((e.usage.clone(), p)),
                }
            }
            let albedo_map = maps.iter().find(|e| {
                ["diffuse", "albedo", "basecolor"].iter().any(|k| contains_ci(&e.usage, k))
            });
            let mut albedo = match albedo_map.and_then(|e| e.map) {
                Some(m) => texture_file(&mut r, m)?,
                None => None,
            };
            if albedo.is_none() {
                albedo = match material {
                    Some(m) => texture_file(&mut r, m)?,
                    None => None,
                };
            }
            let (surface, detail) = if albedo.is_some() {
                (Surface::Textured, None)
            } else if maps.is_empty() {
                (Surface::Plain, None)
            } else {
                let mut biome = None;
                if let Some(e) = maps.iter().find(|e| e.usage == "BiomeTexture") {
                    if let Some(m) = e.map {
                        biome = texture_file(&mut r, m)?.filter(|p| !p.is_empty());
                    }
                }
                if let Some(b) = biome {
                    (Surface::Biome, Some(b.replace('\\', "/")))
                } else if maps.iter().any(|e| e.usage == "FoamMaskTexture" || e.usage == "WaterFlowTexture") {
                    let mname = match material {
                        Some(m) => opt_string(&mut r, m, "Name")?.unwrap_or_default(),
                        None => String::new(),
                    };
                    (if contains_ci(&mname, "blood") { Surface::Blood } else { Surface::Water }, None)
                } else {
                    (Surface::Unknown, Some(maps.iter().map(|e| e.usage.as_str()).collect::<Vec<_>>().join(", ")))
                }
            };
            // Each part owns its attributes (rest-pose baking may edit them). The final
            // group can take the original vectors, avoiding a copy for single-group meshes.
            let (positions, normals, uvs) = if ordinal + 1 == group_count {
                std::mem::take(&mut attributes)
            } else {
                attributes.clone()
            };
            parts.push(ImportedPart {
                name: name.clone(),
                render_layer: layer,
                positions,
                normals,
                uvs,
                indices: if group_count == 1 && c as usize == indices.len() {
                    std::mem::take(&mut indices)
                } else {
                    indices[s as usize..(s + c) as usize].to_vec()
                },
                material_maps,
                texture_source: albedo,
                surface,
                surface_detail: detail,
                group: (mi, first, count),
                material_row: (mi >= 0 && (mi as usize) < bindings.len()).then(|| first_row + mi as usize),
                raw_mesh,
            });
        }
    }
    if parts.is_empty() {
        return err(format!("{source}: no renderable meshes"));
    }
    let model_type = match opt_object(&mut r, root, "ExtendedData")? {
        Some(e) => opt_int(&mut r, e, "modelType")?,
        None => None,
    };
    refs.sort_by_key(|a| a.to_ascii_lowercase());
    refs.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    Ok(ImportedModel {
        // deps 1209 lh-srcid: the source is not hashed on load (see `source_sha256`).
        source_sha256: None,
        source,
        parts,
        materials,
        model_type,
        raw,
        texture_refs: refs,
    })
}

fn raw_block(r: &mut Reader, field: Field) -> Result<Option<RawBlock>> {
    let Some((definition, count, bytes)) = g(r.array_rows(field))? else { return Ok(None) };
    let fields = definition.members.into_iter()
        .map(|m| RawField { name: m.name, kind: m.kind, array: m.array, offset: m.offset, size: m.size })
        .collect();
    Ok(Some(RawBlock { count, stride: definition.size, fields, bytes: bytes.into_owned() }))
}

impl RawField {
    /// GR2 member type name (exporter text).
    pub fn type_name(&self) -> Option<&'static str> {
        Some(match self.kind {
            10 => "Real32",
            11 => "Int8",
            12 => "UInt8",
            13 => "BinormalInt8",
            14 => "NormalUInt8",
            15 => "Int16",
            16 => "UInt16",
            17 => "BinormalInt16",
            18 => "NormalUInt16",
            19 => "Int32",
            20 => "UInt32",
            21 => "Real16",
            _ => return None,
        })
    }
}

impl ImportedModel {
    /// grass_clutter: (x, z) of every part position.
    pub fn positions_xz(&self) -> impl Iterator<Item = [f32; 2]> + '_ {
        self.parts.iter().flat_map(|p| p.positions.chunks_exact(3).map(|v| [v[0], v[2]]))
    }
    /// This model with [`Self::source_sha256`] set to the SHA-256 of `bytes` (its original file).
    pub fn with_source_sha256(mut self, bytes: &[u8]) -> Self {
        self.source_sha256 = Some(Sha256::digest(bytes).into());
        self
    }
    /// Lower-case hex of the source SHA-256. Panics when the model was imported without it
    /// ([`import_model`]): the exporter and inventory checks import with [`import_model_hashed`].
    pub fn sha256_hex(&self) -> String {
        match &self.source_sha256 {
            Some(s) => hex(s),
            None => panic!("{}: source SHA-256 not computed (import with import_model_hashed)", self.source),
        }
    }
    /// This model's parts laid out like the exporter, starting at byte `base`.
    pub fn write_parts(&self, out: &mut Vec<u8>) -> Vec<PartLayout> {
        // One reservation for the whole model and block writes per field (the
        // byte-wise appends through a boxed iterator were 0.9 CPU-seconds of a profiled join).
        fn put<T: Copy>(out: &mut Vec<u8>, v: &[T], le: fn(T) -> [u8; 4]) -> (usize, usize) {
            let at = out.len();
            out.resize(at + 4 * v.len(), 0);
            for (d, x) in out[at..].chunks_exact_mut(4).zip(v) {
                d.copy_from_slice(&le(*x));
            }
            (at, v.len())
        }
        let words: usize = self.parts.iter().map(|p| p.positions.len() + p.normals.len() + p.uvs.len() + p.indices.len()).sum();
        out.reserve_exact(4 * words);
        let mut layouts = Vec::with_capacity(self.parts.len());
        for p in &self.parts {
            let positions = put(out, &p.positions, f32::to_le_bytes);
            let normals = put(out, &p.normals, f32::to_le_bytes);
            let uvs = put(out, &p.uvs, f32::to_le_bytes);
            let indices = put(out, &p.indices, u32::to_le_bytes);
            layouts.push(PartLayout { positions, normals, uvs, indices });
        }
        layouts
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Exporter preview size of an original `.texture`: the first mip whose larger
/// side is at most `max` (or the last mip). `None` when the header is unreadable.
pub fn preview_size(texture: &[u8], max: u32) -> Option<(u32, u32)> {
    let u = |at: usize| texture.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
    if texture.len() < 44 || u(0)? != 0x2845_443C {
        return None;
    }
    let (w, h, mips) = (u(8)?, u(12)?, u(28)?);
    if w == 0 || h == 0 || !(1..=16).contains(&mips) {
        return None;
    }
    let mut mip = 0;
    while mip + 1 < mips && (w >> mip).max(h >> mip) > max {
        mip += 1;
    }
    Some(((w >> mip).max(1), (h >> mip).max(1)))
}

/// Exporter preview file name of a texture source.
pub fn preview_name(source: &str) -> String {
    let lower = source.replace('\\', "/").to_ascii_lowercase();
    format!("{}.png", &hex(&Sha256::digest(lower.as_bytes()))[..20])
}

/// Ordered original extraction roots (first hit wins) for models and textures.
#[derive(Clone, Debug)]
pub struct ModelRoots(pub Vec<PathBuf>);
impl ModelRoots {
    pub fn find(&self, path: &str) -> Option<PathBuf> {
        let rel = path.replace('\\', "/").to_ascii_lowercase();
        if !rel.starts_with("data/") || rel.split('/').any(|p| p.is_empty() || p == "." || p == ".." || p.contains(':')) {
            return None;
        }
        // arrow GameFiles: the mirror root extracts from the game storage on demand.
        d2r_assets::gamefiles::find(&self.0, &rel)
    }
    pub fn read(&self, path: &str) -> Result<Vec<u8>> {
        let rel = path.replace('\\', "/").to_ascii_lowercase();
        if !rel.starts_with("data/") || rel.split('/').any(|p| p.is_empty() || p == "." || p == ".." || p.contains(':')) {
            return Err(ImportError(format!("original file not extracted: {path}")));
        }
        d2r_assets::gamefiles::read_from_roots(&self.0, &rel).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                ImportError(format!("original file not extracted: {path}"))
            } else {
                ImportError(format!("{path}: {e}"))
            }
        })
    }
    pub fn import(&self, path: &str) -> Result<ImportedModel> {
        import_model(path, &self.read(path)?)
    }
    /// The endless read order: from_window_sources roots, then `.local/extracted`.
    pub fn endless(repo: &Path) -> Self {
        if let Some(g) = d2r_assets::gamefiles::active() {
            return Self(vec![g.mirror().to_path_buf()]);
        }
        let mut v: Vec<PathBuf> = [
            "artifacts/blood-moor-map-worker/source",
            "artifacts/blood-moor-endless151/source",
            "artifacts/blood-moor-endless151/pipeline17/region-5/source",
            ".local/extracted",
        ]
        .iter()
        .map(|r| repo.join(r))
        .collect();
        v.retain(|p| p.is_dir());
        Self(v)
    }
}

/// Minimal ordered JSON value with exporter (.NET indented) text output.
enum J {
    Null,
    Int(i64),
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(&'static str, J)>),
    Map(Vec<(String, J)>),
}
fn js(s: &str) -> J {
    J::Str(s.to_owned())
}
fn jopt(s: &Option<String>) -> J {
    s.as_ref().map_or(J::Null, |s| js(s))
}
fn esc(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '"' | '<' | '>' | '&' | '\'' | '+' | '`' => out.push_str(&format!("\\u{:04X}", c as u32)),
            c if (' '..='~').contains(&c) => out.push(c),
            c => {
                let mut b = [0u16; 2];
                for u in c.encode_utf16(&mut b) {
                    out.push_str(&format!("\\u{:04X}", u));
                }
            }
        }
    }
    out.push('"');
}
impl J {
    fn write(&self, ind: usize, out: &mut String) {
        let nl = |out: &mut String, n: usize| {
            out.push_str("\r\n");
            for _ in 0..n {
                out.push_str("  ");
            }
        };
        match self {
            J::Null => out.push_str("null"),
            J::Int(i) => out.push_str(&i.to_string()),
            J::Str(s) => esc(s, out),
            J::Arr(a) if a.is_empty() => out.push_str("[]"),
            J::Arr(a) => {
                out.push('[');
                for (i, v) in a.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    nl(out, ind + 1);
                    v.write(ind + 1, out);
                }
                nl(out, ind);
                out.push(']');
            }
            J::Obj(o) => Self::object(o.iter().map(|(k, v)| (*k, v)), o.is_empty(), ind, out),
            J::Map(o) => Self::object(o.iter().map(|(k, v)| (k.as_str(), v)), o.is_empty(), ind, out),
        }
    }
    fn object<'a>(it: impl Iterator<Item = (&'a str, &'a J)>, empty: bool, ind: usize, out: &mut String) {
        if empty {
            out.push_str("{}");
            return;
        }
        out.push('{');
        for (i, (k, v)) in it.enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str("\r\n");
            for _ in 0..ind + 1 {
                out.push_str("  ");
            }
            esc(k, out);
            out.push_str(": ");
            v.write(ind + 1, out);
        }
        out.push_str("\r\n");
        for _ in 0..ind {
            out.push_str("  ");
        }
        out.push('}');
    }
}

/// Recipe header (`region-model-recipe.json` id/name/category).
pub struct Recipe<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub category: &'a str,
}

/// The exporter products of one recipe.
pub struct RecipeExport {
    pub mesh_bin: Vec<u8>,
    pub asset_json: String,
    pub missing_textures: Vec<String>,
}

/// Reproduce the exporter `mesh.bin` + `asset.json` for `models` (recipe order).
/// `texture`: preview size of an extracted texture (lower-case path), `None` = missing.
/// `models` carry their source SHA-256 ([`import_model_hashed`]); `sources[].sha256` is written from it.
pub fn export_recipe(recipe: &Recipe, models: &[&ImportedModel], texture: &dyn Fn(&str) -> Option<(u32, u32)>) -> RecipeExport {
    let mut mesh = Vec::new();
    let mut parts = Vec::new();
    let mut textures: Vec<(String, J)> = Vec::new();
    let mut missing: BTreeSet<String> = BTreeSet::new();
    let (mut vertices, mut triangles) = (0i64, 0i64);
    let mut tex = |src: Option<&str>, missing: &mut BTreeSet<String>| -> J {
        let Some(src) = src else { return J::Null };
        let key = src.replace('\\', "/").to_ascii_lowercase();
        let Some((w, h)) = texture(&key) else {
            missing.insert(key);
            return J::Null;
        };
        let name = preview_name(&key);
        if !textures.iter().any(|(k, _)| *k == key) {
            textures.push((key, J::Obj(vec![("file", js(&name)), ("width", J::Int(w as i64)), ("height", J::Int(h as i64))])));
        }
        js(&name)
    };
    let field = |(o, c): (usize, usize), ty: &str| J::Obj(vec![("offset", J::Int(o as i64)), ("count", J::Int(c as i64)), ("type", js(ty))]);
    for m in models {
        let layouts = m.write_parts(&mut mesh);
        for (p, l) in m.parts.iter().zip(layouts) {
            vertices += (p.positions.len() / 3) as i64;
            triangles += (p.indices.len() / 3) as i64;
            let normal = p.material_maps.iter().find(|(k, _)| contains_ci(k, "normal")).map(|(_, v)| v.as_str());
            let orm = p
                .material_maps
                .iter()
                .find(|(k, _)| k.to_ascii_lowercase().starts_with("orm") || contains_ci(k, "occlusionroughness"))
                .map(|(_, v)| v.as_str());
            let t = tex(p.texture_source.as_deref(), &mut missing);
            let nt = tex(normal, &mut missing);
            let ot = tex(orm, &mut missing);
            parts.push(J::Obj(vec![
                ("name", js(&p.name)),
                ("source", js(&m.source)),
                ("renderLayer", J::Int(p.render_layer as i64)),
                ("positions", field(l.positions, "float32")),
                ("normals", field(l.normals, "float32")),
                ("uvs", field(l.uvs, "float32")),
                ("indices", field(l.indices, "uint32")),
                ("joints", J::Null),
                ("weights", J::Null),
                ("texture", t),
                ("normalTexture", nt),
                ("ormTexture", ot),
                ("materialMaps", J::Map(p.material_maps.iter().map(|(k, v)| (k.clone(), js(v))).collect())),
                ("textureSource", jopt(&p.texture_source)),
                ("surface", js(p.surface.name())),
                ("surfaceDetail", jopt(&p.surface_detail)),
            ]));
        }
    }
    let sources = models
        .iter()
        .map(|m| J::Obj(vec![("path", js(&m.source)), ("sha256", js(&m.sha256_hex()))]))
        .collect();
    let missing_textures: Vec<String> = missing.into_iter().collect();
    let doc = J::Obj(vec![
        ("version", J::Int(1)),
        ("id", js(recipe.id)),
        ("name", js(recipe.name)),
        ("category", js(recipe.category)),
        ("units", js("D2R source coordinates, Y up")),
        ("mesh", js("mesh.bin")),
        ("parts", J::Arr(parts)),
        ("textures", J::Map(textures)),
        ("clips", J::Arr(vec![])),
        ("bones", J::Null),
        ("vertexCount", J::Int(vertices)),
        ("triangleCount", J::Int(triangles)),
        ("sources", J::Arr(sources)),
        ("missingTextures", J::Arr(missing_textures.iter().map(|s| js(s)).collect())),
        ("validations", J::Arr(vec![])),
    ]);
    let mut asset_json = String::new();
    doc.write(0, &mut asset_json);
    RecipeExport { mesh_bin: mesh, asset_json, missing_textures }
}

/// One topology group of a shadow-proxy mesh (the caster's draw unit; cull from its material).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProxyGroup {
    /// `(TriFirst * 3, TriCount * 3)` into [`ShadowProxyMesh::indices`].
    pub indices: (u32, u32),
    /// The group material's `ExtendedData.IsDoubleSided` != 0 or HairMaterial technique (cull NONE), as the
    /// visible casters' `map_shadows::material_sides`.
    pub double_sided: bool,
    /// The group material's `ExtendedData.technique` (`None`: no material or no technique).
    pub technique: Option<String>,
}

/// A mesh bound by a source Model whose `ExtendedData.isShadowProxy` is set.
#[derive(Clone, Debug)]
pub struct ShadowProxyMesh {
    /// The proxy Model's name and the bound mesh's name.
    pub model: String,
    pub name: String,
    /// Whether the root `Meshes` list holds this mesh too (our visible import reads that list).
    pub in_root_meshes: bool,
    /// The exact declared vertex rows (the caster reads them as the visible rows: raw20 position at offset 0).
    pub vertices: RawBlock,
    /// `ExtendedData.VertexScale` of the mesh (default 1; the packet's visible raw rows ignore it too).
    pub vertex_scale: f32,
    pub indices: Vec<u32>,
    pub groups: Vec<ProxyGroup>,
}

/// Shadow proxy groups in a `.model` file (STATIC). The original loader walks `Models`
/// instead of the root `Meshes` list. For each model it reads the
/// `ExtendedData.isShadowProxy` flag (first byte != 0) and `lodLevel` (first byte), and puts every
/// `MeshBindings[k].Mesh` of a proxy Model into bucket 0xFD, the others into their LOD bucket. A resource
/// with any proxy Model sets its has-proxy byte; the shadow passes then draw the 0xFD bucket only, and the
/// camera passes never draw it.
#[derive(Clone, Debug, Default)]
pub struct ShadowProxies {
    pub meshes: Vec<ShadowProxyMesh>,
    /// `(model name, member kind, first byte)` of every Model's `isShadowProxy` field (audit).
    pub flags: Vec<(String, u32, u8)>,
    /// Root `Meshes` names bound only by proxy Models (the original never draws them in colour).
    pub root_proxy_only: Vec<String>,
}
impl ShadowProxies {
    /// The original's has-proxy byte: any proxy Model in the file.
    pub fn has_proxy(&self) -> bool {
        self.flags.iter().any(|(_, _, b)| *b != 0)
    }
}

fn first_byte(r: &mut Reader, n: Node, name: &str) -> Result<Option<(u32, u8)>> {
    let Some(f) = opt_field(r, n, name)? else { return Ok(None) };
    Ok(Some((f.member.kind, g(r.bytes(f.data, 1))?[0])))
}

fn proxy_group_material(r: &mut Reader, bindings: &[Option<Node>], index: i64) -> Result<(bool, Option<String>)> {
    let Some(m) = (index >= 0).then(|| bindings.get(index as usize).copied().flatten()).flatten() else { return Ok((false, None)) };
    let Some(ext) = opt_object(r, m, "ExtendedData")? else { return Ok((false, None)) };
    let mut double = false;
    if let Some(f) = opt_field(r, ext, "IsDoubleSided")? {
        double |= g(r.number(f, 0))? != 0.;
    }
    let technique = opt_string(r, ext, "technique")?;
    double |= technique.as_deref() == Some("HairMaterial");
    Ok((double, technique))
}

/// The shadow-proxy meshes of an original `.model` (see [`ShadowProxies`]). Empty when the
/// file has no proxy Model. A proxy mesh without vertices or topology is an error (fail closed).
pub fn shadow_proxies(source: &str, bytes: &[u8]) -> Result<ShadowProxies> {
    let mut r = g(Reader::new(bytes))?;
    let root = r.root();
    let root_meshes: Vec<(d2r_assets::gr2::Ref, String)> = opt_array(&mut r, root, "Meshes")?
        .into_iter()
        .map(|m| Ok((m.data, opt_string(&mut r, m, "Name")?.unwrap_or_default())))
        .collect::<Result<_>>()?;
    let mut out = ShadowProxies::default();
    let mut bound_normal = BTreeSet::new();
    let mut bound_proxy: Vec<(String, Node)> = Vec::new();
    for model in opt_array(&mut r, root, "Models")? {
        let name = opt_string(&mut r, model, "Name")?.unwrap_or_default();
        let proxy = match opt_object(&mut r, model, "ExtendedData")? {
            Some(ext) => first_byte(&mut r, ext, "isShadowProxy")?,
            None => None,
        };
        if let Some((kind, b)) = proxy {
            out.flags.push((name.clone(), kind, b));
        }
        let is_proxy = proxy.is_some_and(|(_, b)| b != 0);
        for binding in opt_array(&mut r, model, "MeshBindings")? {
            let Some(mesh) = opt_object(&mut r, binding, "Mesh")? else { continue };
            if is_proxy {
                bound_proxy.push((name.clone(), mesh));
            } else {
                bound_normal.insert((mesh.data.section, mesh.data.offset));
            }
        }
    }
    for (model, mesh) in bound_proxy {
        let name = opt_string(&mut r, mesh, "Name")?.unwrap_or_default();
        let in_root_meshes = root_meshes.iter().any(|(d, _)| *d == mesh.data);
        if in_root_meshes && !bound_normal.contains(&(mesh.data.section, mesh.data.offset)) {
            out.root_proxy_only.push(name.clone());
        }
        let bindings: Vec<Option<Node>> = opt_array(&mut r, mesh, "MaterialBindings")?
            .into_iter()
            .map(|b| opt_object(&mut r, b, "Material"))
            .collect::<Result<_>>()?;
        let vertex_field = match opt_object(&mut r, mesh, "PrimaryVertexData")? {
            Some(v) => opt_field(&mut r, v, "Vertices")?,
            None => None,
        };
        let Some(vertices) = (match vertex_field {
            Some(f) => raw_block(&mut r, f)?,
            None => None,
        }) else {
            return err(format!("{source}: shadow proxy {model}/{name} has no vertices"));
        };
        let Some(topology) = opt_object(&mut r, mesh, "PrimaryTopology")? else {
            return err(format!("{source}: shadow proxy {model}/{name} has no topology"));
        };
        let indices = g(r.topology_indices(topology))?;
        if indices.is_empty() || !valid_triangles(&indices, vertices.count) {
            return err(format!("{source}: invalid triangle indices in shadow proxy {name}"));
        }
        let mut vertex_scale = 1.0f32;
        if let Some(e) = opt_object(&mut r, mesh, "ExtendedData")? {
            if let Some(f) = opt_field(&mut r, e, "VertexScale")? {
                vertex_scale = g(r.number(f, 0))?;
            }
        }
        let mut groups = Vec::new();
        for gnode in opt_array(&mut r, topology, "Groups")? {
            let mi = opt_int(&mut r, gnode, "MaterialIndex")?.unwrap_or(0);
            let first = opt_int(&mut r, gnode, "TriFirst")?.unwrap_or(0);
            let count = opt_int(&mut r, gnode, "TriCount")?.unwrap_or(0);
            if first < 0 || count < 0 || ((first + count) * 3) as usize > indices.len() {
                return err(format!("{source}: invalid shadow proxy group range in {name}"));
            }
            let (double_sided, technique) = proxy_group_material(&mut r, &bindings, mi)?;
            groups.push(ProxyGroup { indices: ((first * 3) as u32, (count * 3) as u32), double_sided, technique });
        }
        if groups.is_empty() {
            let (double_sided, technique) = proxy_group_material(&mut r, &bindings, 0)?;
            groups.push(ProxyGroup { indices: (0, indices.len() as u32), double_sided, technique });
        }
        out.meshes.push(ShadowProxyMesh { model, name, in_root_meshes, vertices, vertex_scale, indices, groups });
    }
    Ok(out)
}

#[cfg(test)]
mod topology_tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn triangle_vertex_bounds() {
        assert!(valid_triangles(&[0, 1, 2], 3));
        assert!(!valid_triangles(&[0, 1], 3));
        assert!(!valid_triangles(&[0, 1, 3], 3));
        assert!(!valid_triangles(&[0, 1, u32::MAX], 3));
        assert_eq!(charge_large_parts(204, 3, 2, 3), Some(0));
        assert_eq!(charge_large_parts(203, 3, 2, 3), None);
        assert_eq!(charge_large_parts(LARGE_PART_BUDGET, 1_000_000, 1_000_000, 3), None);
        assert_eq!(charge_large_parts(LARGE_PART_BUDGET, usize::MAX, 1, 3), None);
    }

    fn check_import(path: &str, bytes: &[u8]) -> Result<()> {
        let mut reader = g(Reader::new(bytes))?;
        let root = reader.root();
        let meshes = opt_array(&mut reader, root, "Meshes")?;
        let mut large = None;
        for (i, mesh) in meshes.into_iter().enumerate() {
            let Some(topology) = opt_object(&mut reader, mesh, "PrimaryTopology")? else { continue };
            let Some(field) = opt_field(&mut reader, topology, "Indices")? else { continue };
            let count = g(reader.int(field.data))? as usize;
            if count > ARRAY_LIMIT as usize {
                let data = g(reader.pointer(g(field.data.add(4))?))?;
                large = Some((i, data, count));
                break;
            }
        }
        let Some((i, data, count)) = large else { return err("missing large topology") };
        // The glass scan uses read_model. Compare its entire index buffer directly
        // to the source before dropping it to make room for the map import.
        let start = Instant::now();
        let model = g(d2r_assets::model::read_model(&mut reader))?;
        let read_time = start.elapsed();
        let source = g(reader.bytes(data, count * 4))?;
        let mesh = &model.meshes[i];
        if mesh.indices.len() != count || !mesh.indices.iter().zip(source.chunks_exact(4))
            .all(|(index, word)| index.to_le_bytes().as_slice() == word)
        {
            return err("read_model index mismatch");
        }
        let vertices = mesh.vertices.len();
        let groups = mesh.groups.len();
        drop(model);

        let start = Instant::now();
        let imported = import_model(path, bytes)?;
        let import_time = start.elapsed();
        let mut offset = 0;
        let mut parts = 0;
        for part in imported.parts.iter().filter(|part| part.raw_mesh == i) {
            let (_, first, triangles) = part.group;
            if first * 3 != offset as i64 || triangles * 3 != part.indices.len() as i64
                || offset + part.indices.len() > count
                || !part.indices.iter().zip(source[offset * 4..].chunks_exact(4))
                    .all(|(index, word)| index.to_le_bytes().as_slice() == word)
            {
                return err("map part index mismatch");
            }
            offset += part.indices.len();
            parts += 1;
        }
        if offset != count || parts != groups {
            return err("map parts do not cover the original topology");
        }
        let part_bytes: usize = imported.parts.iter()
            .map(|p| 4 * (p.positions.len() + p.normals.len() + p.uvs.len() + p.indices.len())).sum();
        println!("{path} vertices={vertices} groups={groups} indices={count} part_bytes={part_bytes} read_model={read_time:?} import={import_time:?}");
        Ok(())
    }

    #[test]
    fn installed_large_mesh_topologies() {
        let files = d2r_assets::gamefiles::require();
        let mut errors = Vec::new();
        for rel in [
            "tests/test_cube_tex_lod0",
            "tests/test_cube_tex_lod1",
            "tests/test_cube_water_lod0",
            "tests/test_cube_water_lod1",
            "act2/tomb/act2_tomb_tyrael_tiles/tyrael_tile01_lod0",
            "act2/tomb/act2_tomb_tyrael_tiles/tyrael_tile02_lod0",
            "act2/town/act2_town_building_props/tavern_props_lod0",
            "act3/travincal/act3_travincal_bodies/pile01_lod0",
            "expansion/town/expansion_town_structures/expansion_town_structure09_int/model/structure09_lod0",
            "expansion/town/expansion_town_structures/structure02_lod0",
            "expansion/town/expansion_town_structures/structure09_ext_lod0",
            "expansion/town/expansion_town_structures/structure09_int_lod0",
            "expansion/wildtemple/expansion_wildtemple_temple/temple01_a_lod0",
        ] {
            let path = format!("data/hd/env/model/{rel}.model");
            if let Err(e) = g(files.read(&path)).and_then(|bytes| check_import(&path, &bytes)) {
                errors.push(format!("{path}: {e}"));
            }
        }
        assert!(errors.is_empty(), "{errors:#?}");
    }
}

#[cfg(test)]
mod lazy_source_sha_tests {
    use super::*;

    fn bare(source: &str) -> ImportedModel {
        ImportedModel {
            source: source.into(),
            source_sha256: None,
            parts: Vec::new(),
            materials: Vec::new(),
            model_type: None,
            raw: Vec::new(),
            texture_refs: Vec::new(),
        }
    }

    /// deps 1209 lh-srcid (CPU test): the exporter digest is filled on request and equals a
    /// direct SHA-256 of the source bytes; a model without it panics in `sha256_hex` instead of
    /// exporting a wrong value.
    #[test]
    fn source_sha256_on_request() {
        let bytes = b"original model bytes".to_vec();
        let m = bare("data/t_lod0.model");
        assert_eq!(m.source_sha256, None);
        let want: [u8; 32] = Sha256::digest(&bytes).into();
        let m = m.with_source_sha256(&bytes);
        assert_eq!(m.source_sha256, Some(want));
        assert_eq!(m.sha256_hex(), hex(&want));
        assert!(std::panic::catch_unwind(|| bare("data/u_lod0.model").sha256_hex()).is_err());
    }

    /// deps 1209 lh-srcid (CPU test, installed game files via `D2R_GAME_FILES`):
    /// `import_model` does not hash the source; `import_model_hashed` gives the same
    /// model with the SHA-256 of the bytes.
    #[test]
    fn import_model_does_not_hash() {
        let g = d2r_assets::gamefiles::require();
        let path = "data/hd/env/foliage/act1/model/act1_trees_maple/act1_tree_maple03_lod0.model";
        let bytes = g.read(path).unwrap();
        let plain = import_model(path, &bytes).unwrap();
        assert_eq!(plain.source_sha256, None, "no hash on load");
        let hashed = import_model_hashed(path, &bytes).unwrap();
        assert_eq!(hashed.source_sha256, Some(Sha256::digest(&bytes).into()));
        assert_eq!((hashed.parts.len(), hashed.materials.len(), hashed.texture_refs.clone()), (plain.parts.len(), plain.materials.len(), plain.texture_refs.clone()));
    }
}

#[cfg(test)]
mod shadow_proxy_tests {
    use super::*;

    fn declaration(b: &RawBlock) -> Vec<(String, u32, u32, u32)> {
        b.fields.iter().map(|f| (f.name.clone(), f.kind, f.array, f.offset)).collect()
    }
    fn root_declarations(bytes: &[u8]) -> Vec<(u32, Vec<(String, u32, u32, u32)>)> {
        let m = import_model("audit", bytes).unwrap();
        m.raw.iter().filter_map(|r| r.vertices.as_ref()).map(|b| (b.stride, declaration(b))).collect()
    }

    /// The Act I cottage and Lut Gholein tavern models carry shadow-proxy
    /// Models whose meshes lie outside the root `Meshes`; their rows have the visible meshes' raw20 declaration
    /// (the caster program reads them unchanged); floors have none.
    #[test]
    fn installed_cottage_and_tavern_proxies() {
        let g = d2r_assets::gamefiles::require();
        let tavern = ["/level01_lod0.model", "/level02_lod0.model"];
        let is_tavern = |p: &str| p.contains("act2_town_building_tavern/") && tavern.iter().any(|suffix| p.ends_with(*suffix));
        let mut picked: Vec<String> = g
            .paths()
            .filter(|p| is_tavern(p) || (p.contains("act2") && (p.ends_with("/level01.model") || p.ends_with("/level02.model"))) || (p.contains("act1_outdoors_cottages") && p.ends_with("_lod0.model")))
            .map(str::to_string)
            .collect();
        picked.sort();
        for suffix in tavern {
            assert!(picked.iter().any(|p| p.ends_with(suffix)), "missing {suffix}");
        }
        println!("shadow-proxy picked {}", picked.len());
        let (mut with, mut floors) = (0, 0);
        for rel in &picked {
            let bytes = g.read(rel).unwrap();
            let p = shadow_proxies(rel, &bytes).unwrap();
            if is_tavern(rel) {
                assert!(p.has_proxy(), "{rel}: expected a tavern proxy");
            }
            let roots = root_declarations(&bytes);
            for m in &p.meshes {
                let tris: u32 = m.groups.iter().map(|g| g.indices.1 / 3).sum();
                println!(
                    "shadow-proxy {rel}: proxy {}/{} in_root {} stride {} verts {} tris {} scale {} groups {:?} same_decl_as_root {}",
                    m.model, m.name, m.in_root_meshes, m.vertices.stride, m.vertices.count, tris, m.vertex_scale, m.groups,
                    roots.iter().any(|(s, d)| *s == m.vertices.stride && *d == declaration(&m.vertices))
                );
                assert!(!m.in_root_meshes, "{rel}: proxy {} in root Meshes", m.name);
                assert_eq!(m.vertices.stride, 20, "{rel}: proxy {} rows", m.name);
            }
            println!("shadow-proxy {rel}: flags {:?} root-proxy-only {:?}", p.flags, p.root_proxy_only);
            with += p.has_proxy() as usize;
            if rel.contains("floor") {
                floors += 1;
                assert!(!p.has_proxy(), "{rel}: floor with a proxy");
            }
        }
        println!("shadow-proxy with proxies {with} of {}, floors {floors}", picked.len());
        assert!(with >= 2, "cottage and tavern proxies");
    }

    /// Which files carry shadow-proxy Models, their
    /// flag types, row strides and declarations against the file's root meshes, techniques and vertex scales.
    #[test]
    #[ignore = "audit: reads every installed .model (run with --ignored)"]
    fn installed_shadow_proxy_scan() {
        let g = d2r_assets::gamefiles::require();
        let mut all: Vec<String> = g.paths().filter(|p| p.ends_with(".model")).map(str::to_string).collect();
        all.sort();
        let t0 = std::time::Instant::now();
        let (mut files, mut proxies, mut fails, mut zero_flag) = (0, 0, 0, 0);
        let mut strides = std::collections::BTreeMap::<u32, usize>::new();
        let mut kinds = std::collections::BTreeMap::<u32, usize>::new();
        let mut techniques = std::collections::BTreeMap::<String, usize>::new();
        let mut scales = std::collections::BTreeMap::<String, usize>::new();
        let mut same_decl = (0, 0);
        for rel in &all {
            let Ok(bytes) = g.read(rel) else { fails += 1; continue };
            let p = match shadow_proxies(rel, &bytes) {
                Ok(p) => p,
                Err(e) => {
                    println!("shadow-proxy-scan FAIL {rel}: {e}");
                    fails += 1;
                    continue;
                }
            };
            for (_, k, b) in &p.flags {
                *kinds.entry(*k).or_default() += 1;
                zero_flag += (*b == 0) as usize;
            }
            if !p.has_proxy() {
                continue;
            }
            files += 1;
            let roots = std::panic::catch_unwind(|| root_declarations(&bytes)).unwrap_or_default();
            for m in &p.meshes {
                proxies += 1;
                *strides.entry(m.vertices.stride).or_default() += 1;
                *scales.entry(format!("{}", m.vertex_scale)).or_default() += 1;
                for gr in &m.groups {
                    *techniques.entry(format!("{:?} double {}", gr.technique, gr.double_sided)).or_default() += 1;
                }
                let same = roots.iter().any(|(s, d)| *s == m.vertices.stride && *d == declaration(&m.vertices));
                same_decl.0 += same as usize;
                same_decl.1 += 1;
                println!("shadow-proxy-scan {rel}: {}/{} in_root {} stride {} verts {} idx {} same_decl {same}", m.model, m.name, m.in_root_meshes, m.vertices.stride, m.vertices.count, m.indices.len());
            }
            if !p.root_proxy_only.is_empty() {
                println!("shadow-proxy-scan {rel}: root meshes bound only by proxies {:?}", p.root_proxy_only);
            }
        }
        println!("shadow-proxy-scan SUMMARY models {} files-with-proxy {files} proxy-meshes {proxies} fails {fails} zero-flag {zero_flag} flag-kinds {kinds:?} strides {strides:?} scales {scales:?} same-decl {same_decl:?} techniques {techniques:?} in {:.1}s", all.len(), t0.elapsed().as_secs_f64());
    }
}
