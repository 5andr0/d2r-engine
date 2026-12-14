//! Fixed original Clutter assets/biome metadata, not placement or render admission.
use crate::{
    authority::{AssetSpec, Pin, SnapshotStore, SourceCapability, Ticket, parse_sha},
    bank::{self, Error, OriginalInputs, Result, StagingBudget},
    snapshot::Snapshot,
};
use d2r_assets::{
    gr2::{Node, Reader},
    model::{self, RawVertexStream},
    source::AssetBytes,
    texture,
};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    sync::Arc,
};
#[path = "clutter_profile.rs"]
mod profile;
pub use profile::{BIOME_LOGICAL, BIOME_SHA};
#[cfg(test)]
#[path = "clutter_tests.rs"]
mod tests;

fn need(v: bool, reason: &'static str) -> Result<()> {
    if v {
        Ok(())
    } else {
        Err(Error::Invalid(reason))
    }
}
fn req<'a>(v: &'a Value, key: &str) -> Result<&'a Value> {
    v.as_object()
        .and_then(|v| v.get(key))
        .ok_or(Error::Invalid("required Clutter metadata field"))
}
fn text<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    req(v, key)?
        .as_str()
        .ok_or(Error::Invalid("Clutter source string"))
}
fn array(r: &mut Reader, node: Node, name: &str) -> Result<Vec<Node>> {
    let f = r.find(node, name)?;
    Ok(r.array(f)?)
}
fn object(r: &mut Reader, node: Node, name: &str) -> Result<Node> {
    let f = r.find(node, name)?;
    Ok(r.object(f)?)
}
fn string(r: &mut Reader, node: Node, name: &str) -> Result<String> {
    let f = r.find(node, name)?;
    Ok(r.string(f)?)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ModelRequest {
    pub declared: String,
    pub physical: String,
}
pub fn supported_models() -> Vec<ModelRequest> {
    profile::MODELS
        .iter()
        .map(|m| ModelRequest {
            declared: m.declared.into(),
            physical: m.physical.into(),
        })
        .collect()
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Quality {
    Ultra,
    High,
    Medium,
    Low,
}
impl Quality {
    fn field(self) -> &'static str {
        match self {
            Self::Ultra => "terrainDataUltra",
            Self::High => "terrainDataHigh",
            Self::Medium => "terrainDataMed",
            Self::Low => "terrainDataLow",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct SourceScalar {
    pub original_kind: u32,
    pub bits: u32,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MaterialFields {
    pub alpha_threshold_enabled: Option<SourceScalar>,
    pub alpha_threshold: Option<SourceScalar>,
    pub is_double_sided: Option<SourceScalar>,
}
impl MaterialFields {
    fn list(&self) -> [Option<SourceScalar>; 3] {
        [
            self.alpha_threshold_enabled,
            self.alpha_threshold,
            self.is_double_sided,
        ]
    }
}
fn scalar(r: &mut Reader, n: Node, name: &str, kind: u32) -> Result<Option<SourceScalar>> {
    if !r.has(n, name)? {
        return Ok(None);
    }
    let f = r.find(n, name)?;
    need(
        f.member.kind == kind && f.member.array == 0 && f.member.size == 4,
        "Clutter scalar type",
    )?;
    let bits = u32::from_le_bytes(r.bytes(f.data, 4)?.try_into().unwrap());
    if kind == 10 {
        need(f32::from_bits(bits).is_finite(), "finite Clutter scalar")?;
    }
    Ok(Some(SourceScalar {
        original_kind: kind,
        bits,
    }))
}
fn fields(r: &mut Reader, n: Node) -> Result<MaterialFields> {
    need(
        string(r, n, "technique")? == "ClutterMaterial",
        "original ClutterMaterial family",
    )?;
    Ok(MaterialFields {
        alpha_threshold_enabled: scalar(r, n, "AlphaThresholdEnabled", 19)?,
        alpha_threshold: scalar(r, n, "AlphaThreshold", 10)?,
        is_double_sided: scalar(r, n, "IsDoubleSided", 19)?,
    })
}
/// Descriptive FIRST request only. No selected live mode, GPU slots or complete passes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FirstRequest {
    pub fixture_renderer_flag: bool,
    pub vertex_family: &'static str,
    pub pixel_family: &'static str,
    pub vertex_options: Vec<(u32, u32)>,
    pub pixel_options: Vec<(u32, u32)>,
}
fn alternatives(f: &MaterialFields, has_source_color: bool) -> Result<[FirstRequest; 2]> {
    let enabled = f
        .alpha_threshold_enabled
        .ok_or(Error::Invalid("missing Clutter threshold mode"))?;
    need(
        enabled.original_kind == 19 && enabled.bits <= 1,
        "Clutter threshold boolean",
    )?;
    Ok([false, true].map(|flag| {
        let shadow = enabled.bits == 1 && !flag;
        FirstRequest {
            fixture_renderer_flag: flag,
            vertex_family: if shadow {
                "clutter_shadows_v"
            } else {
                "clutter_v"
            },
            pixel_family: if shadow {
                "alpha_threshold_velocity_p"
            } else if enabled.bits == 1 {
                "foliage_p"
            } else {
                "models_p"
            },
            vertex_options: vec![(12, u32::from(has_source_color))],
            pixel_options: if shadow {
                vec![(30, 1)]
            } else if enabled.bits == 1 {
                vec![(30, 0), (32, 1)]
            } else {
                vec![(18, 0), (30, 0), (31, 0), (32, 0), (33, 0), (15, 0)]
            },
        }
    }))
}
#[derive(Clone, Debug, Serialize)]
pub struct BiomeRecord {
    pub source_sha256: [u8; 32],
    pub quality: Quality,
    pub layer_index: u32,
    pub layer_name: String,
    pub layer_clutter_density: f64,
    pub clutter_index: u32,
    pub declared_model: String,
    pub physical_model: String,
    pub component: Value,
}
fn biome_rows(
    b: &Snapshot,
    requested: &[ModelRequest],
    qualities: &[Quality],
) -> Result<Vec<BiomeRecord>> {
    let value = crate::encoded::parse_json(b.bytes())?;
    let mut rows = vec![];
    for q in qualities {
        let layers = req(req(&value, q.field())?, "terrainLayers")?
            .as_array()
            .ok_or(Error::Invalid("Clutter biome layers"))?;
        for (li, l) in layers.iter().enumerate() {
            let list = req(l, "Clutter")?
                .as_array()
                .ok_or(Error::Invalid("Clutter biome row array"))?;
            for (ci, c) in list.iter().enumerate() {
                let declared = text(c, "ModelFilename")?;
                let Some(m) = requested.iter().find(|m| m.declared == declared) else {
                    continue;
                };
                need(text(c, "type")? == "Clutter", "Clutter biome row type")?;
                for name in ["Density", "RotationMax"] {
                    need(
                        req(c, name)?.as_f64().is_some_and(f64::is_finite),
                        "finite Clutter biome scalar",
                    )?;
                }
                for name in ["Scale", "Sink"] {
                    for axis in ["x", "y"] {
                        need(
                            req(req(c, name)?, axis)?
                                .as_f64()
                                .is_some_and(f64::is_finite),
                            "finite Clutter biome range",
                        )?;
                    }
                }
                need(
                    req(c, "IsFloorModel")?.is_boolean(),
                    "Clutter floor metadata boolean",
                )?;
                let density = req(l, "ClutterDensity")?
                    .as_f64()
                    .filter(|v| v.is_finite())
                    .ok_or(Error::Invalid("Clutter layer density"))?;
                rows.push(BiomeRecord {
                    source_sha256: b.sha256(),
                    quality: *q,
                    layer_index: li.try_into().map_err(|_| Error::Invalid("layer index"))?,
                    layer_name: text(l, "name")?.into(),
                    layer_clutter_density: density,
                    clutter_index: ci.try_into().map_err(|_| Error::Invalid("clutter index"))?,
                    declared_model: declared.into(),
                    physical_model: m.physical.clone(),
                    component: c.clone(),
                });
            }
        }
    }
    Ok(rows)
}
struct Producer {
    source: SourceCapability,
    store: SnapshotStore,
    scratch: StagingBudget,
    original: OriginalInputs,
    biome: Snapshot,
}
#[derive(Clone)]
pub struct ClutterProducer {
    inner: Arc<Producer>,
}
struct Plan {
    producer: Arc<Producer>,
    requested: Vec<ModelRequest>,
    rows: Vec<BiomeRecord>,
    content: [u8; 32],
}
#[derive(Clone)]
pub struct ClutterPlan {
    inner: Arc<Plan>,
}
impl ClutterPlan {
    pub fn key(&self) -> &str {
        "clutter/fixed-lod0-resource-profile12"
    }
    pub fn content(&self) -> [u8; 32] {
        self.inner.content
    }
    fn check(&self, t: &Ticket) -> Result<()> {
        self.inner.producer.source.check_ticket(t)?;
        need(
            t.key() == self.key() && t.content() == self.content(),
            "Clutter exact demand content",
        )
    }
}
struct Life {
    plan: ClutterPlan,
    ticket: Ticket,
    pin: Pin,
}
impl Life {
    fn check(&self) -> Result<()> {
        self.plan.check(&self.ticket)?;
        self.pin.check()?;
        Ok(())
    }
}
struct Geometry {
    sha: [u8; 32],
    name: String,
    raw: RawVertexStream,
    indices: Arc<[u32]>,
    groups: Vec<[u32; 3]>,
    scale: f32,
    layer: u32,
}
#[derive(Clone)]
pub struct GeometryView {
    data: Arc<Geometry>,
    life: Arc<Life>,
}
impl GeometryView {
    pub fn name(&self) -> &str {
        &self.data.name
    }
    pub fn source_sha256(&self) -> [u8; 32] {
        self.data.sha
    }
    pub fn vertex_scale_bits(&self) -> u32 {
        self.data.scale.to_bits()
    }
    pub fn render_layer(&self) -> u32 {
        self.data.layer
    }
    pub fn raw(&self) -> Result<&RawVertexStream> {
        self.life.check()?;
        Ok(&self.data.raw)
    }
    pub fn indices(&self) -> Result<&[u32]> {
        self.life.check()?;
        Ok(&self.data.indices)
    }
    pub fn groups(&self) -> Result<&[[u32; 3]]> {
        self.life.check()?;
        Ok(&self.data.groups)
    }
    pub fn same_allocation(&self, b: &Self) -> bool {
        Arc::ptr_eq(&self.data, &b.data)
    }
}
struct Image {
    id: [u8; 32],
    sha: [u8; 32],
    declaration: Value,
    ranges: Vec<Range<usize>>,
}
#[derive(Clone)]
pub struct ImageView {
    data: Arc<Image>,
    life: Arc<Life>,
}
impl ImageView {
    pub fn id(&self) -> [u8; 32] {
        self.data.id
    }
    pub fn source_sha256(&self) -> [u8; 32] {
        self.data.sha
    }
    pub fn descriptor(&self) -> &Value {
        &self.data.declaration
    }
    pub fn mip_count(&self) -> usize {
        self.data.ranges.len()
    }
    pub fn mip(&self, n: usize) -> Result<&[u8]> {
        self.life.check()?;
        let r = self
            .data
            .ranges
            .get(n)
            .ok_or(Error::Invalid("Clutter mip index"))?;
        Ok(&self.life.pin.snapshot(self.data.id)?.bytes()[r.clone()])
    }
    pub fn same_allocation(&self, b: &Self) -> bool {
        Arc::ptr_eq(&self.data, &b.data)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum MapOrigin {
    SourceProperty,
    ProvenGrassMissingBackscatter,
}
#[derive(Clone)]
pub struct MapBinding {
    pub field: String,
    pub logical_name: String,
    pub origin: MapOrigin,
    image: ImageView,
}
impl MapBinding {
    pub fn image(&self) -> &ImageView {
        &self.image
    }
}
#[derive(Clone)]
pub struct MaterialBinding {
    pub declared_model: String,
    pub physical_model: String,
    pub mesh_name: String,
    pub material_name: String,
    pub group: [u32; 3],
    pub fields: MaterialFields,
    pub first_requests: [FirstRequest; 2],
    geometry: GeometryView,
    maps: Vec<MapBinding>,
}
impl MaterialBinding {
    pub fn geometry(&self) -> &GeometryView {
        &self.geometry
    }
    pub fn maps(&self) -> Result<&[MapBinding]> {
        self.geometry.life.check()?;
        Ok(&self.maps)
    }
}
pub struct ClutterAssetProduct {
    life: Arc<Life>,
    bindings: Vec<MaterialBinding>,
}
impl ClutterAssetProduct {
    pub fn check(&self) -> Result<()> {
        self.life.check()
    }
    pub fn bindings(&self) -> Result<&[MaterialBinding]> {
        self.check()?;
        Ok(&self.bindings)
    }
    pub fn biome_records(&self) -> Result<&[BiomeRecord]> {
        self.check()?;
        Ok(&self.life.plan.inner.rows)
    }
    pub fn pin(&self) -> Result<Pin> {
        self.check()?;
        Ok(self.life.pin.clone())
    }
    pub fn unavailable(&self) -> &'static [&'static str] {
        &[
            "source scatter/instance producer and transforms",
            "actual renderer-mode selection and complete Clutter pass/program contracts",
            "constructor CB, sampler/state and coherent global/frame inputs",
            "TerrainDecal/Stamp processing",
            "GPU/world/cache admission",
        ]
    }
}
fn profile_for(r: &ModelRequest) -> Result<&'static profile::ModelProfile> {
    profile::MODELS
        .iter()
        .find(|m| m.declared == r.declared && m.physical == r.physical)
        .ok_or(Error::Invalid(
            "exact canonical Clutter declaration to fixed LOD0 association",
        ))
}
fn validate_requests(requested: &[ModelRequest], qualities: &[Quality]) -> Result<()> {
    need(
        !requested.is_empty() && requested.len() <= profile::MODELS.len(),
        "Clutter request bound",
    )?;
    let mut seen = BTreeSet::new();
    for r in requested {
        profile_for(r)?;
        need(seen.insert(&r.declared), "duplicate Clutter request")?;
    }
    need(
        qualities.len() <= 4 && qualities.iter().collect::<BTreeSet<_>>().len() == qualities.len(),
        "explicit unique biome qualities",
    )
}
impl ClutterProducer {
    pub fn new(
        source: SourceCapability,
        store: SnapshotStore,
        scratch: StagingBudget,
        original: OriginalInputs,
        biome: Snapshot,
    ) -> Result<Self> {
        source.check()?;
        need(store.same_domain(&source.domain()), "Clutter same Domain")?;
        need(
            biome.sha256() == parse_sha(BIOME_SHA)?,
            "exact Clutter source biome snapshot",
        )?;
        need(
            original.models.len() <= 8 && original.textures.len() <= 22,
            "bounded original Clutter inputs",
        )?;
        for (name, s) in &original.models {
            let m = profile::MODELS
                .iter()
                .find(|m| m.physical == name)
                .ok_or(Error::Invalid("unknown loaded Clutter profile"))?;
            need(
                s.sha256() == parse_sha(m.sha)?,
                "Clutter model hash association",
            )?;
        }
        for (name, s) in &original.textures {
            let (_, sha, _) = profile::TEXTURES
                .iter()
                .find(|(n, _, _)| n == name)
                .ok_or(Error::Invalid("unknown loaded Clutter texture"))?;
            need(
                s.sha256() == parse_sha(sha)?,
                "Clutter texture hash association",
            )?;
        }
        Ok(Self {
            inner: Arc::new(Producer {
                source,
                store,
                scratch,
                original,
                biome,
            }),
        })
    }
    pub fn plan(
        &self,
        requested: Vec<ModelRequest>,
        qualities: Vec<Quality>,
    ) -> Result<ClutterPlan> {
        self.inner.source.check()?;
        validate_requests(&requested, &qualities)?;
        let mut h = Sha256::new();
        h.update(b"source-clutter12/fixed-lod0-resource-v1\0");
        h.update(serde_json::to_vec(&requested).map_err(|_| Error::Invalid("request encoding"))?);
        h.update(serde_json::to_vec(&qualities).map_err(|_| Error::Invalid("quality encoding"))?);
        h.update(self.inner.biome.sha256());
        for r in &requested {
            let p = profile_for(r)?;
            let s = self
                .inner
                .original
                .models
                .get(p.physical)
                .ok_or(Error::Invalid("missing requested original Clutter model"))?;
            h.update(s.sha256());
            for m in p.meshes {
                for (_, name, _) in m.maps {
                    let s = self
                        .inner
                        .original
                        .textures
                        .get(&name.to_ascii_lowercase())
                        .ok_or(Error::Invalid("missing requested original Clutter texture"))?;
                    h.update(s.sha256());
                }
            }
        }
        let rows = biome_rows(&self.inner.biome, &requested, &qualities)?;
        self.inner.source.check()?;
        Ok(ClutterPlan {
            inner: Arc::new(Plan {
                producer: self.inner.clone(),
                requested,
                rows,
                content: h.finalize().into(),
            }),
        })
    }
    pub fn prepare(&self, plan: ClutterPlan, ticket: Ticket) -> Result<ClutterAssetProduct> {
        need(
            Arc::ptr_eq(&self.inner, &plan.inner.producer),
            "foreign Clutter plan",
        )?;
        plan.check(&ticket)?;
        let mut pending = vec![];
        let mut names = BTreeSet::new();
        for request in &plan.inner.requested {
            plan.check(&ticket)?;
            let p = profile_for(request)?;
            let s = &self.inner.original.models[p.physical];
            // Reader's bounded decompressed section ceiling, acquired BEFORE decode.
            // Retained output geometry/source snapshots are separately accounted.
            let _decode = self.inner.scratch.acquire(128 * 1024 * 1024)?;
            let mut reader = Reader::new(s.bytes())?;
            let model = model::read_model(&mut reader)?;
            need(
                model.meshes.len() == p.meshes.len(),
                "complete known Clutter mesh set",
            )?;
            let root = reader.root();
            let nodes = array(&mut reader, root, "Meshes")?;
            need(
                nodes.len() == model.meshes.len(),
                "Clutter source mesh join",
            )?;
            for (mesh, node) in model.meshes.iter().zip(nodes) {
                plan.check(&ticket)?;
                let mp = p
                    .meshes
                    .iter()
                    .find(|m| m.name == mesh.name)
                    .ok_or(Error::Invalid("unknown Clutter mesh binding"))?;
                need(
                    !mesh.skinned && mesh.raw_vertices.count() == mp.vertices,
                    "static complete Clutter vertex profile",
                )?;
                validate_layout(&mesh.raw_vertices, mp.stride)?;
                need(
                    <[u8; 32]>::from(Sha256::digest(mesh.raw_vertices.bytes()))
                        == parse_sha(mp.raw_sha)?,
                    "exact original Clutter raw vertices",
                )?;
                let material_nodes = array(&mut reader, node, "MaterialBindings")?;
                need(
                    !mesh.groups.is_empty() && mesh.groups.len() <= 64,
                    "Clutter group bound",
                )?;
                let geometry = Arc::new(Geometry {
                    sha: s.sha256(),
                    name: mesh.name.clone(),
                    raw: mesh.raw_vertices.clone(),
                    indices: mesh.indices.clone().into(),
                    groups: mesh
                        .groups
                        .iter()
                        .map(|g| [g.first_index, g.index_count, g.material])
                        .collect(),
                    scale: mesh.vertex_scale,
                    layer: mesh.render_layer,
                });
                for g in &mesh.groups {
                    let end = (g.first_index as usize)
                        .checked_add(g.index_count as usize)
                        .ok_or(Error::Invalid("Clutter group overflow"))?;
                    need(
                        end <= mesh.indices.len() && g.index_count > 0 && g.index_count % 3 == 0,
                        "Clutter group range",
                    )?;
                    let node = *material_nodes
                        .get(g.material as usize)
                        .ok_or(Error::Invalid("Clutter group material index"))?;
                    let material = object(&mut reader, node, "Material")?;
                    need(
                        string(&mut reader, material, "Name")? == mp.material,
                        "Clutter material name join",
                    )?;
                    let ext = object(&mut reader, material, "ExtendedData")?;
                    let f = fields(&mut reader, ext)?;
                    need(
                        f.list().map(|x| x.map(|x| (x.original_kind, x.bits))) == mp.fields,
                        "Clutter source scalar presence and bits",
                    )?;
                    let maps = map_requests(p, mp, &g.texture_maps)?;
                    for (_, name, _) in &maps {
                        names.insert(name.to_ascii_lowercase());
                    }
                    pending.push((
                        request.clone(),
                        geometry.clone(),
                        mp.material.to_string(),
                        [g.first_index, g.index_count, g.material],
                        f,
                        maps,
                    ));
                }
            }
        }
        let mut total = 0u64;
        for n in &names {
            total = total
                .checked_add(bank::reported_mip_bytes(
                    self.inner.original.textures[n].bytes(),
                )?)
                .ok_or(Error::Staging)?;
        }
        let _scratch = self
            .inner
            .scratch
            .acquire(total.checked_mul(2).ok_or(Error::Staging)?)?;
        let mut images = BTreeMap::new();
        let mut decoded = BTreeMap::new();
        let mut specs = BTreeMap::new();
        for n in &names {
            plan.check(&ticket)?;
            let s = &self.inner.original.textures[n];
            let t = texture::read_texture(s.bytes())?;
            let tag = profile::TEXTURES
                .iter()
                .find(|(name, _, _)| name == n)
                .ok_or(Error::Invalid("unknown Clutter requested map"))?
                .2;
            need(t.source_format == tag, "Clutter original view tag")?;
            t.source_view_format()?;
            let declaration = bank::declaration(&t)?;
            let spec = AssetSpec::from_declaration(&declaration)?;
            let id = spec.id();
            let mut at = 0;
            let ranges = t
                .mips
                .iter()
                .map(|m| {
                    let start = at;
                    at += m.bytes.len();
                    start..at
                })
                .collect();
            images.insert(
                n.clone(),
                Arc::new(Image {
                    id,
                    sha: s.sha256(),
                    declaration,
                    ranges,
                }),
            );
            specs.insert(id, spec);
            decoded.insert(n.clone(), t);
        }
        plan.check(&ticket)?;
        let reservation = self
            .inner
            .store
            .reserve(&specs.values().cloned().collect::<Vec<_>>())?;
        let mut snapshots = BTreeMap::new();
        for n in &names {
            plan.check(&ticket)?;
            let id = images[n].id;
            if snapshots.contains_key(&id) {
                continue;
            }
            let spec = &specs[&id];
            let snapshot = if let Some(s) = reservation.cached(id)? {
                s
            } else {
                let size = usize::try_from(spec.bytes()).map_err(|_| Error::Staging)?;
                let mut bytes = Vec::with_capacity(size);
                for m in &decoded[n].mips {
                    bytes.extend_from_slice(&m.bytes);
                }
                need(bytes.len() == size, "complete original Clutter mip payload")?;
                let bytes = AssetBytes::new(n.as_str(), bytes);
                Snapshot::admit(&bytes, spec.bytes(), spec.payload_sha256())?
            };
            snapshots.insert(id, snapshot);
        }
        drop(decoded);
        plan.check(&ticket)?;
        let pin = reservation.complete(
            &specs
                .iter()
                .map(|(id, s)| (s.clone(), snapshots[id].clone()))
                .collect::<Vec<_>>(),
        )?;
        plan.check(&ticket)?;
        let life = Arc::new(Life { plan, ticket, pin });
        let mut bindings = vec![];
        for (r, g, material, group, f, maps) in pending {
            let first_requests = alternatives(
                &f,
                g.raw
                    .fields()
                    .iter()
                    .any(|field| field.name == "DiffuseColor0"),
            )?;
            let maps = maps
                .into_iter()
                .map(|(field, name, origin)| MapBinding {
                    field,
                    logical_name: name.clone(),
                    origin,
                    image: ImageView {
                        data: images[&name.to_ascii_lowercase()].clone(),
                        life: life.clone(),
                    },
                })
                .collect();
            bindings.push(MaterialBinding {
                declared_model: r.declared,
                physical_model: r.physical,
                mesh_name: g.name.clone(),
                material_name: material,
                group,
                fields: f,
                first_requests,
                geometry: GeometryView {
                    data: g,
                    life: life.clone(),
                },
                maps,
            });
        }
        life.check()?;
        Ok(ClutterAssetProduct { life, bindings })
    }
}
fn map_requests(
    p: &profile::ModelProfile,
    m: &profile::MeshProfile,
    actual: &model::TextureMaps,
) -> Result<Vec<(String, String, MapOrigin)>> {
    let mut out = vec![];
    for (field, expected, fallback) in m.maps {
        let path = actual.get(*field);
        let origin = if *fallback {
            need(
                p.physical
                    == "data/hd/env/model/global/decorator/act1/outdoors/act1_outdoors_grass/grass_clump01_lod0.model"
                    && (*field) == "BackscatterTexture"
                    && (*expected) == "data/hd/global/textures/black4x4_alb.texture"
                    && path.is_none(),
                "only proven original two grass missing-backscatter bindings",
            )?;
            MapOrigin::ProvenGrassMissingBackscatter
        } else {
            need(
                path.is_some_and(|p| p.to_ascii_lowercase() == expected.to_ascii_lowercase()),
                "exact original Clutter material map",
            )?;
            MapOrigin::SourceProperty
        };
        // Keep the actual source-property spelling; fallback is the original request string.
        out.push((
            field.to_string(),
            path.cloned().unwrap_or_else(|| expected.to_string()),
            origin,
        ));
    }
    Ok(out)
}
fn validate_layout(raw: &RawVertexStream, stride: u32) -> Result<()> {
    let mut expected = vec![
        ("Position", 17, 4, 0, 8),
        ("Normal", 13, 4, 8, 4),
        ("Tangent", 13, 4, 12, 4),
    ];
    if stride == 24 {
        expected.push(("DiffuseColor0", 14, 4, 16, 4));
    } else {
        need(stride == 20, "Clutter raw profile stride")?;
    }
    expected.push(("TextureCoordinates0", 21, 2, stride - 4, 4));
    need(
        raw.stride() == stride
            && raw.fields().len() == expected.len()
            && raw
                .fields()
                .iter()
                .zip(expected)
                .all(|(f, (name, kind, count, offset, size))| {
                    f.name == name
                        && f.original_kind == kind
                        && f.array_len == count
                        && f.offset == offset
                        && f.byte_size == size
                }),
        "exact Clutter raw20/raw24 declaration",
    )
}
