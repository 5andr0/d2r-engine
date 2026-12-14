//! Fixed source Grunge inputs, not terrain blending or a seeded placement generator.
//! Original uriver entities are distinct from authored scene_anchor27 placement.
use crate::{
    authority::{AssetSpec, Pin, SnapshotStore, SourceCapability, Ticket, parse_sha},
    bank::{self, Error, OriginalInputs, Result, StagingBudget},
    snapshot::Snapshot,
    terrain,
};
use d2r_assets::{
    gr2::{Node, Reader},
    model::{self, RawVertexStream},
    source::AssetBytes,
    texture,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, ops::Range, sync::Arc};
#[cfg(test)]
#[path = "grunge_tests.rs"]
mod tests;
pub const VERTEX_SHADER_SHA: &str =
    "86f4e86f236d3c5ae512733c3d54e319f08e6c8c299057eebbb3b6708e262340";
pub const PIXEL_SHADER_SHA: &str =
    "c78f003c4b1c0e81ea1ab2b83938ea5abd0b1234e94334e005f128e5fc5db605";
pub const PRESET: &str = "data/hd/env/preset/act1/outdoors/uriver.json";
pub const PRESET_SHA: &str = "d66840844e7ab98c7991898c202dd85eaa5754c795ac58efd5669df3a88f4202";
pub const MODEL: &str = "data/hd/env/model/global/grunge/dirt/grunge_act3_mud01_100_lod0.model";
/// Exact declared-to-physical binding for this explicit LOD0 profile. Other LODs
/// exist; this is not an automatic or current native LOD-selection algorithm.
pub const DECLARED_MODEL: &str = "data/hd/env/model/global/grunge/dirt/grunge_act3_mud01_100.model";
const MODELS: [(&str, &str); 1] = [(
    MODEL,
    "1766d37d331b4b536add86e2d7cad45b20c9e45d1153a3389d5f3eee4e736a97",
)];
const MAPS: [(&str, &str); 3] = [
    (
        "AlbedoTexture",
        "data/hd/env/texture/global/decal/act3/act3_mud01_alb.texture",
    ),
    (
        "NormalTexture",
        "data/hd/env/texture/global/decal/act3/act3_mud01_nrm.texture",
    ),
    (
        "ORMTexture",
        "data/hd/env/texture/global/decal/act3/act3_mud01_orm.texture",
    ),
];
/// Retained scene_anchor27 fixture, not original global placement authority.
pub const REGION_ORIGIN: [f64; 3] = [320., 0., 240.];
pub const PRESET_ANCHOR: [f64; 3] = [-1.4142135381698608, 0., -1.4142135381698608];
fn need(ok: bool, s: &'static str) -> Result<()> {
    if ok { Ok(()) } else { Err(Error::Invalid(s)) }
}
fn req<'a>(v: &'a Value, k: &str) -> Result<&'a Value> {
    v.as_object()
        .and_then(|v| v.get(k))
        .ok_or(Error::Invalid("required grunge source field"))
}
fn text<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    req(v, k)?
        .as_str()
        .ok_or(Error::Invalid("grunge source string"))
}
fn vector(v: &Value) -> Result<[f64; 3]> {
    let a = v.as_array().ok_or(Error::Invalid("grunge vector"))?;
    need(a.len() == 3, "grunge vector length")?;
    let mut out = [0.; 3];
    for i in 0..3 {
        out[i] = a[i]
            .as_f64()
            .filter(|x| x.is_finite())
            .ok_or(Error::Invalid("finite grunge vector"))?
    }
    Ok(out)
}
fn object(r: &mut Reader, n: Node, key: &str) -> Result<Node> {
    let f = r.find(n, key)?;
    Ok(r.object(f)?)
}
fn array(r: &mut Reader, n: Node, key: &str) -> Result<Vec<Node>> {
    let f = r.find(n, key)?;
    Ok(r.array(f)?)
}
fn original_material(r: &mut Reader, n: Node) -> Result<u32> {
    let f = r.find(n, "technique")?;
    need(
        f.member.kind == 8 && r.string(f)? == "GrungeMaterial",
        "original GrungeMaterial",
    )?;
    let f = r.find(n, "IsDoubleSided")?;
    need(
        f.member.kind == 19 && f.member.array == 0 && r.number(f, 0)? == 0.,
        "original single-sided source profile",
    )?;
    let f = r.find(n, "AlphaIntensity")?;
    need(
        f.member.kind == 10 && f.member.array == 0,
        "original AlphaIntensity scalar type",
    )?;
    let alpha = r.number(f, 0)?;
    need(alpha.is_finite(), "finite original AlphaIntensity")?;
    Ok(alpha.to_bits())
}
fn validate_chain(row: &Value, preset: &Value) -> Result<()> {
    need(
        text(req(row, "model")?, "filename")? == DECLARED_MODEL
            && text(row, "resolvedModel")? == MODEL,
        "exact declared Grunge model to LOD0 resource association",
    )?;
    need(
        text(row, "kind")? == "preset" && text(row, "source")? == PRESET,
        "fixed original preset provenance",
    )?;
    let chain = req(row, "transformChain")?
        .as_array()
        .ok_or(Error::Invalid("source chain"))?;
    need(chain.len() == 1, "fixed direct source entity chain")?;
    let link = &chain[0];
    need(text(link, "source")? == PRESET, "chain source")?;
    let id = req(link, "id")?
        .as_u64()
        .and_then(|x| u32::try_from(x).ok())
        .ok_or(Error::Invalid("entity id"))?;
    let entities = req(preset, "entities")?
        .as_array()
        .ok_or(Error::Invalid("preset entities"))?;
    let matching: Vec<_> = entities
        .iter()
        .filter(|e| e.get("id").and_then(Value::as_u64) == Some(id as u64))
        .collect();
    need(matching.len() == 1, "unique original entity")?;
    let e = matching[0];
    need(
        text(e, "name")? == text(link, "entity")?,
        "original entity name",
    )?;
    let components = req(e, "components")?
        .as_array()
        .ok_or(Error::Invalid("source components"))?;
    for (kind, value) in [
        ("TransformDefinitionComponent", req(link, "transform")?),
        ("ModelDefinitionComponent", req(row, "model")?),
    ] {
        let selected: Vec<_> = components
            .iter()
            .filter(|c| c.get("type").and_then(Value::as_str) == Some(kind))
            .collect();
        need(
            selected.len() == 1 && selected[0] == value,
            "exact original component association",
        )?;
    }
    Ok(())
}
fn determinant(m: terrain::Mat) -> f64 {
    m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
}
#[derive(Clone)]
pub struct ShaderInputs {
    pub vertex: Snapshot,
    pub pixel: Snapshot,
}
impl ShaderInputs {
    fn check(&self) -> Result<()> {
        for (s, h) in [
            (&self.vertex, VERTEX_SHADER_SHA),
            (&self.pixel, PIXEL_SHADER_SHA),
        ] {
            need(
                s.sha256() == parse_sha(h)? && s.bytes().starts_with(b"DXBC"),
                "exact grunge program profile",
            )?
        }
        Ok(())
    }
}
struct Producer {
    source: SourceCapability,
    store: SnapshotStore,
    scratch: StagingBudget,
    selection: Snapshot,
    preset: Snapshot,
    original: OriginalInputs,
    shaders: ShaderInputs,
    facts: [u8; 32],
}
#[derive(Clone)]
pub struct GrungeProducer {
    inner: Arc<Producer>,
}
#[derive(Clone)]
struct Instance {
    index: u32,
    source: String,
    record: Value,
    world: terrain::Mat,
    mask: u32,
}
struct Plan {
    producer: Arc<Producer>,
    selected: Vec<Instance>,
    key: String,
    content: [u8; 32],
}
#[derive(Clone)]
pub struct GrungePlan {
    inner: Arc<Plan>,
}
impl GrungePlan {
    pub fn key(&self) -> &str {
        &self.inner.key
    }
    pub fn content(&self) -> [u8; 32] {
        self.inner.content
    }
    fn check(&self, t: &Ticket) -> Result<()> {
        self.inner.producer.source.check_ticket(t)?;
        need(
            t.key() == self.key() && t.content() == self.content(),
            "grunge exact demand content",
        )
    }
}
struct Life {
    plan: GrungePlan,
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
    id: [u8; 32],
    source_sha: [u8; 32],
    raw: RawVertexStream,
    indices: Arc<[u32]>,
    positions: Arc<[[f32; 3]]>,
    uv: Arc<[[f32; 2]]>,
    scale: f32,
    group: [u32; 3],
    alpha: u32,
    name: String,
}
#[derive(Clone)]
pub struct GeometryView {
    data: Arc<Geometry>,
    life: Arc<Life>,
}
impl GeometryView {
    pub fn id(&self) -> [u8; 32] {
        self.data.id
    }
    pub fn source_sha256(&self) -> [u8; 32] {
        self.data.source_sha
    }
    pub fn name(&self) -> &str {
        &self.data.name
    }
    pub fn vertex_scale(&self) -> f32 {
        self.data.scale
    }
    pub fn group(&self) -> [u32; 3] {
        self.data.group
    }
    pub fn raw(&self) -> Result<&RawVertexStream> {
        self.life.check()?;
        Ok(&self.data.raw)
    }
    pub fn source_indices(&self) -> Result<&[u32]> {
        self.life.check()?;
        Ok(&self.data.indices)
    }
    /// Source decoded/scaled positions, shared once; not baked per-instance geometry.
    pub fn positions(&self) -> Result<&[[f32; 3]]> {
        self.life.check()?;
        Ok(&self.data.positions)
    }
    pub fn uvs(&self) -> Result<&[[f32; 2]]> {
        self.life.check()?;
        Ok(&self.data.uv)
    }
    pub fn alpha_intensity_bits(&self) -> Result<u32> {
        self.life.check()?;
        Ok(self.data.alpha)
    }
    /// No full constructor constant-buffer is supplied.
    pub fn complete_material_buffer(&self) -> Option<&[u8]> {
        None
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
            .ok_or(Error::Invalid("grunge mip index"))?;
        Ok(&self.life.pin.snapshot(self.data.id)?.bytes()[r.clone()])
    }
    pub fn same_allocation(&self, b: &Self) -> bool {
        Arc::ptr_eq(&self.data, &b.data)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Vertex,
    Pixel,
}
pub struct Binding {
    pub stage: Stage,
    pub slot: u32,
    pub logical_name: String,
    image: ImageView,
}
impl Binding {
    pub fn image(&self) -> &ImageView {
        &self.image
    }
}
pub struct GrungeDraw {
    pub instance: u32,
    pub source: String,
    pub world: [[f64; 4]; 4],
    pub normal: [[f64; 3]; 3],
    pub determinant_sign: f32,
    pub original_preset_sha256: [u8; 32],
    pub source_record: Value,
    geometry: GeometryView,
}
impl GrungeDraw {
    pub fn geometry(&self) -> &GeometryView {
        &self.geometry
    }
}
pub struct GrungeSurfaceProduct {
    life: Arc<Life>,
    draws: Vec<GrungeDraw>,
    bindings: Vec<Binding>,
}
impl GrungeSurfaceProduct {
    pub fn check(&self) -> Result<()> {
        self.life.check()
    }
    pub fn draws(&self) -> Result<&[GrungeDraw]> {
        self.check()?;
        Ok(&self.draws)
    }
    pub fn bindings(&self) -> Result<&[Binding]> {
        self.check()?;
        Ok(&self.bindings)
    }
    pub fn pin(&self) -> Result<Pin> {
        self.check()?;
        Ok(self.life.pin.clone())
    }
    pub fn shader(&self, stage: Stage) -> Result<&[u8]> {
        self.check()?;
        let s = &self.life.plan.inner.producer.shaders;
        Ok(match stage {
            Stage::Vertex => s.vertex.bytes(),
            Stage::Pixel => s.pixel.bytes(),
        })
    }
    pub fn required_frame_inputs(&self) -> &'static [&'static str] {
        &[
            "Grunge t41 height/frame/scale and CB10 terrain blend inputs",
            "Grunge t35 and coherent lighting/environment/shadow/volume inputs",
            "complete original material constructor/runtime constants",
            "original sampler/pass state and translated Grunge programs",
        ]
    }
}
impl GrungeProducer {
    pub fn new(
        source: SourceCapability,
        store: SnapshotStore,
        scratch: StagingBudget,
        selection: Snapshot,
        preset: Snapshot,
        original: OriginalInputs,
        shaders: ShaderInputs,
    ) -> Result<Self> {
        source.check()?;
        need(store.same_domain(&source.domain()), "grunge same Domain")?;
        shaders.check()?;
        need(
            preset.sha256() == parse_sha(PRESET_SHA)?,
            "exact original uriver preset",
        )?;
        need(
            original.models.len() <= MODELS.len() && selection.len() <= 32 * 1024 * 1024,
            "bounded grunge inputs",
        )?;
        let mut h = Sha256::new();
        h.update(b"source-grunge11/scene-anchor27-v1\0");
        h.update(selection.sha256());
        h.update(preset.sha256());
        for (name, snapshot) in &original.models {
            let expected = MODELS
                .iter()
                .find(|(logical, _)| *logical == name)
                .ok_or(Error::Invalid("unproved original Grunge model profile"))?
                .1;
            need(
                snapshot.sha256() == parse_sha(expected)?,
                "original grunge model logical-name/hash binding",
            )?;
        }
        for (name, s) in original.models.iter().chain(original.textures.iter()) {
            need(
                name.starts_with("data/")
                    && name == &name.to_ascii_lowercase()
                    && !name.contains('\\')
                    && !name
                        .split('/')
                        .any(|s| s == ".." || s == "." || s.is_empty()),
                "logical grunge source name",
            )?;
            h.update((name.len() as u64).to_le_bytes());
            h.update(name);
            h.update(s.sha256());
        }
        h.update(shaders.vertex.sha256());
        h.update(shaders.pixel.sha256());
        let facts = h.finalize().into();
        Ok(Self {
            inner: Arc::new(Producer {
                source,
                store,
                scratch,
                selection,
                preset,
                original,
                shaders,
                facts,
            }),
        })
    }
    pub fn plan(&self) -> Result<GrungePlan> {
        self.inner.source.check()?;
        let value: Value = serde_json::from_slice(self.inner.selection.bytes())
            .map_err(|_| Error::Invalid("grunge selection JSON"))?;
        let origin = vector(req(&value, "regionMapOrigin")?)?;
        need(origin == REGION_ORIGIN, "explicit scene_anchor27 origin")?;
        let preset = crate::encoded::parse_json(self.inner.preset.bytes())?;
        let rows = req(&value, "placements")?
            .as_array()
            .ok_or(Error::Invalid("grunge placements"))?;
        need(rows.len() <= 100_000, "placement bound")?;
        let mut selected = vec![];
        for (index, row) in rows.iter().enumerate() {
            let source = text(row, "resolvedModel")?.to_ascii_lowercase();
            // Source selection is independent of which resources were loaded.
            // Missing a requested known model must never become an implicit
            // three-draw subset of the six-draw source scene.
            let declared_known = row
                .get("model")
                .and_then(|m| m.get("filename"))
                .and_then(Value::as_str)
                == Some(DECLARED_MODEL);
            if !declared_known && !MODELS.iter().any(|(logical, _)| *logical == source) {
                continue;
            }
            validate_chain(row, &preset)?;
            need(
                self.inner.original.models.contains_key(&source),
                "missing requested original Grunge model",
            )?;
            let chain = req(row, "transformChain")?
                .as_array()
                .ok_or(Error::Invalid("source transform chain"))?;
            need(!chain.is_empty() && chain.len() <= 64, "grunge chain bound")?;
            let mut world = terrain::chain_world(&chain[..])?;
            let offset = vector(req(row, "offset")?)?;
            for i in 0..3 {
                world[3][i] += offset[i] - origin[i];
                world[3][i] += PRESET_ANCHOR[i];
            }
            need(
                world
                    .iter()
                    .flatten()
                    .all(|x| x.is_finite() && (*x as f32).is_finite()),
                "finite composed grunge world",
            )?;
            let normal = terrain::normal(world)?;
            need(
                normal
                    .iter()
                    .flatten()
                    .all(|x| x.is_finite() && (*x as f32).is_finite()),
                "finite normal",
            )?;
            let det = determinant(world);
            need(det.is_finite() && det != 0., "finite determinant")?;
            let mask = req(req(row, "model")?, "visibleLayers")?
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .ok_or(Error::Invalid("source visible layers"))?;
            selected.push(Instance {
                index: index as u32,
                source,
                record: row.clone(),
                world,
                mask,
            });
        }
        need(
            !selected.is_empty() && selected.len() <= 4096,
            "grunge instance bound",
        )?;
        self.inner.source.check()?;
        Ok(GrungePlan {
            inner: Arc::new(Plan {
                producer: self.inner.clone(),
                selected,
                key: "grunge/scene-anchor27-selected".into(),
                content: self.inner.facts,
            }),
        })
    }
    pub fn prepare(&self, plan: GrungePlan, ticket: Ticket) -> Result<GrungeSurfaceProduct> {
        need(
            Arc::ptr_eq(&plan.inner.producer, &self.inner),
            "foreign grunge plan",
        )?;
        plan.check(&ticket)?;
        let mut geometry = BTreeMap::new();
        let mut decoded_bytes = 0usize;
        for instance in &plan.inner.selected {
            if geometry.contains_key(&instance.source) {
                continue;
            }
            plan.check(&ticket)?;
            let s = &self.inner.original.models[&instance.source];
            let mut r = Reader::new(s.bytes())?;
            let m = model::read_model(&mut r)?;
            need(m.meshes.len() == 1, "one source Grunge mesh profile")?;
            let m = &m.meshes[0];
            need(
                !m.skinned && m.groups.len() == 1,
                "static single-group grunge profile",
            )?;
            let fields = m.raw_vertices.fields();
            let expected = [
                ("Position", 17, 4, 0, 8),
                ("Normal", 13, 4, 8, 4),
                ("Tangent", 13, 4, 12, 4),
                ("TextureCoordinates0", 21, 2, 16, 4),
            ];
            need(
                m.raw_vertices.stride() == 20
                    && fields.len() == 4
                    && fields.iter().zip(expected).all(|(f, (n, k, a, o, b))| {
                        f.name == n
                            && f.original_kind == k
                            && f.array_len == a
                            && f.offset == o
                            && f.byte_size == b
                    }),
                "original raw20 grunge declaration",
            )?;
            let group = &m.groups[0];
            for (usage, name) in MAPS {
                need(
                    group
                        .texture_maps
                        .get(usage)
                        .map(|s| s.replace('\\', "/").to_ascii_lowercase())
                        .as_deref()
                        == Some(name),
                    "original Grunge material map binding",
                )?;
            }
            need(
                group.first_index as usize + group.index_count as usize <= m.indices.len()
                    && group.index_count % 3 == 0,
                "grunge group range",
            )?;
            let root = r.root();
            let meshes = array(&mut r, root, "Meshes")?;
            need(meshes.len() == 1, "original material mesh join")?;
            let materials = array(&mut r, meshes[0], "MaterialBindings")?;
            let binding = *materials
                .get(group.material as usize)
                .ok_or(Error::Invalid("grunge material index"))?;
            let mat = object(&mut r, binding, "Material")?;
            let ext = object(&mut r, mat, "ExtendedData")?;
            let alpha = original_material(&mut r, ext)?;
            decoded_bytes = decoded_bytes
                .checked_add(
                    m.raw_vertices.bytes().len() + m.indices.len() * 4 + m.vertices.len() * 20,
                )
                .ok_or(Error::Invalid("grunge geometry bytes"))?;
            need(
                decoded_bytes <= 128 * 1024 * 1024,
                "grunge shared geometry bound",
            )?;
            let mut h = Sha256::new();
            h.update(b"source-grunge-geometry11/v1\0");
            h.update(s.sha256());
            h.update(&m.name);
            h.update(m.raw_vertices.bytes());
            for i in &m.indices {
                h.update(i.to_le_bytes());
            }
            geometry.insert(
                instance.source.clone(),
                (
                    Arc::new(Geometry {
                        id: h.finalize().into(),
                        source_sha: s.sha256(),
                        raw: m.raw_vertices.clone(),
                        indices: m.indices.clone().into(),
                        positions: m
                            .vertices
                            .iter()
                            .map(|v| v.position)
                            .collect::<Vec<_>>()
                            .into(),
                        uv: m.vertices.iter().map(|v| v.uv).collect::<Vec<_>>().into(),
                        scale: m.vertex_scale,
                        group: [group.first_index, group.index_count, group.material],
                        alpha,
                        name: m.name.clone(),
                    }),
                    m.render_layer,
                ),
            );
        }
        // No instance bake/allocation: reject geometry whose selected finite transform
        // would overflow the consumer's f32 world-position representation.
        for instance in &plan.inner.selected {
            plan.check(&ticket)?;
            let (g, _) = &geometry[&instance.source];
            for pos in g.positions.iter() {
                for j in 0..3 {
                    let v = (0..3)
                        .map(|k| pos[k] as f64 * instance.world[k][j])
                        .sum::<f64>()
                        + instance.world[3][j];
                    need(
                        v.is_finite() && (v as f32).is_finite(),
                        "finite transformed grunge positions",
                    )?;
                }
            }
        }
        let names = [MAPS[0].1, MAPS[1].1, MAPS[2].1];
        let mut total = 0u64;
        for name in names {
            let s = self
                .inner
                .original
                .textures
                .get(name)
                .ok_or(Error::Invalid("required grunge texture"))?;
            total = total
                .checked_add(bank::reported_mip_bytes(s.bytes())?)
                .ok_or(Error::Staging)?;
        }
        let _scratch = self
            .inner
            .scratch
            .acquire(total.checked_mul(2).ok_or(Error::Staging)?)?;
        let mut images = BTreeMap::new();
        let mut decoded = BTreeMap::new();
        let mut specs = BTreeMap::new();
        for name in names {
            plan.check(&ticket)?;
            let s = &self.inner.original.textures[name];
            let t = texture::read_texture(s.bytes())?;
            let tag = if name == MAPS[0].1 { 62 } else { 61 };
            need(t.source_format == tag, "exact grunge texture/view format")?;
            need(
                t.source_view_format()?.dxgi_format() == if tag == 62 { 78 } else { 77 },
                "typed grunge format association",
            )?;
            let declaration = bank::declaration(&t)?;
            let spec = AssetSpec::from_declaration(&declaration)?;
            let id = spec.id();
            specs.insert(id, spec);
            let mut at = 0;
            let ranges = t
                .mips
                .iter()
                .map(|m| {
                    let a = at;
                    at += m.bytes.len();
                    a..at
                })
                .collect();
            images.insert(
                name,
                Arc::new(Image {
                    id,
                    sha: s.sha256(),
                    declaration,
                    ranges,
                }),
            );
            decoded.insert(name, t);
        }
        plan.check(&ticket)?;
        let reservation = self
            .inner
            .store
            .reserve(&specs.values().cloned().collect::<Vec<_>>())?;
        let mut snapshots = BTreeMap::new();
        for name in names {
            plan.check(&ticket)?;
            let id = images[name].id;
            if snapshots.contains_key(&id) {
                continue;
            }
            let spec = &specs[&id];
            let snapshot = if let Some(s) = reservation.cached(id)? {
                s
            } else {
                let n = usize::try_from(spec.bytes())
                    .map_err(|_| Error::Invalid("grunge payload size"))?;
                let mut b = Arc::<[u8]>::new_uninit_slice(n);
                let target = Arc::get_mut(&mut b).unwrap();
                let mut at = 0;
                for mip in &decoded[name].mips {
                    for value in mip.bytes.iter() {
                        target[at].write(*value);
                        at += 1;
                    }
                }
                need(at == n, "complete Grunge payload initialization")?;
                // SAFETY: every byte of the exact checked allocation was initialized above.
                let b = unsafe { b.assume_init() };
                let a = AssetBytes::new(name, b);
                Snapshot::admit(&a, spec.bytes(), spec.payload_sha256())?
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
        let mut draws = vec![];
        for instance in &life.plan.inner.selected {
            let (g, layer) = &geometry[&instance.source];
            if instance.mask & layer == 0 {
                continue;
            }
            draws.push(GrungeDraw {
                instance: instance.index,
                source: instance.source.clone(),
                world: instance.world,
                normal: terrain::normal(instance.world)?,
                determinant_sign: if determinant(instance.world) > 0. {
                    1.
                } else {
                    -1.
                },
                original_preset_sha256: self.inner.preset.sha256(),
                source_record: instance.record.clone(),
                geometry: GeometryView {
                    data: g.clone(),
                    life: life.clone(),
                },
            });
        }
        need(!draws.is_empty(), "no visible selected grunge")?;
        let bindings = [
            (Stage::Pixel, 10, MAPS[0].1),
            (Stage::Pixel, 11, MAPS[1].1),
            (Stage::Pixel, 12, MAPS[2].1),
        ]
        .into_iter()
        .map(|(stage, slot, name)| Binding {
            stage,
            slot,
            logical_name: name.into(),
            image: ImageView {
                data: images[name].clone(),
                life: life.clone(),
            },
        })
        .collect();
        life.check()?;
        Ok(GrungeSurfaceProduct {
            life,
            draws,
            bindings,
        })
    }
}
