//! Source Water inputs, not a water renderer, fluid simulator or seeded river generator.
//! The scene29 selection/rebase is an explicit authored adapter profile.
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
pub const VERTEX_SHADER_SHA: &str =
    "d189aecafe708b4d120a71a7bec1527b662e159db49e761f7dc30e68fd07058a";
pub const PIXEL_SHADER_SHA: &str =
    "c3ac426052a491b82f909e73f22ef04f327c7dec1c7230dd614eff2ff3246f27";
pub const FLOW: &str = "data/hd/env/texture/global/water/default_water.texture";
/// This bounded profile admits these original resources only. A new original
/// resource version/profile requires separate source evidence, never a fallback.
const MODELS: [(&str, &str); 2] = [
    (
        "data/hd/env/model/act1/outdoors/act1_outdoors_rivers/act1_outdoors_river_half01_lod0.model",
        "ebb3b96d334da7190744ceb094a6ebc2b35733186d789ac675bd03d60d9bff5b",
    ),
    (
        "data/hd/env/model/act1/outdoors/act1_outdoors_rivers/act1_outdoors_river_half02_lod0.model",
        "76a49b2ac2c97d1bddbc47e8ea37983f0da5910e33de25e52b800e99397337a1",
    ),
];
const MAPS: [(&str, &str); 3] = [
    (
        "NormalTexture",
        "data/hd/env/texture/global/water/water_ocean01_nrm.texture",
    ),
    (
        "DetailNormalTexture",
        "data/hd/env/texture/global/water/water_ocean02_nrm.texture",
    ),
    (
        "FoamMaskTexture",
        "data/hd/env/texture/global/water/foam_ocean01_msk.texture",
    ),
];
/// The first27 words only. Row6.w and all of rows7/8 remain unavailable.
const WORD_FIELDS: [(&str, u32); 21] = [
    ("ShallowAlbedo", 3),
    ("ShallowAlpha", 1),
    ("DeepAlbedo", 3),
    ("DeepAlpha", 1),
    ("WaterTransmissionDistanceMax", 1),
    ("SimulationNormalIntensity", 1),
    ("SimulationFlowSpeed", 1),
    ("SimulationTextureScale", 1),
    ("SimulationDisplacementScale", 1),
    ("WaterFlowNormalIntensity", 1),
    ("WaterFlowNormalSpeed", 1),
    ("WaterFlowNormalTextureScale", 1),
    ("WaterFlowNormalDetailTextureScale", 1),
    ("WaterFlowNormalDetailIntensity", 1),
    ("WaterFlowDirection", 1),
    ("WaterFlowIntensity", 1),
    ("FoamAlbedo", 3),
    ("ShoreFoamDepth", 1),
    ("ShoreFoamAnimationSpeed", 1),
    ("ShoreFoamTextureScale", 1),
    ("Roughness", 1),
];
fn need(ok: bool, s: &'static str) -> Result<()> {
    if ok { Ok(()) } else { Err(Error::Invalid(s)) }
}
fn req<'a>(v: &'a Value, k: &str) -> Result<&'a Value> {
    v.as_object()
        .and_then(|v| v.get(k))
        .ok_or(Error::Invalid("required water source field"))
}
fn text<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    req(v, k)?
        .as_str()
        .ok_or(Error::Invalid("water source string"))
}
fn vector(v: &Value) -> Result<[f64; 3]> {
    let a = v.as_array().ok_or(Error::Invalid("water vector"))?;
    need(a.len() == 3, "water vector length")?;
    let mut out = [0.; 3];
    for i in 0..3 {
        out[i] = a[i]
            .as_f64()
            .filter(|x| x.is_finite())
            .ok_or(Error::Invalid("finite water vector"))?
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
fn original_material(r: &mut Reader, n: Node) -> Result<[u32; 27]> {
    let f = r.find(n, "technique")?;
    need(
        f.member.kind == 8 && r.string(f)? == "WaterMaterial",
        "original WaterMaterial",
    )?;
    let f = r.find(n, "UseFlowTexture")?;
    need(
        f.member.kind == 19 && f.member.array == 0 && r.number(f, 0)? == 0.,
        "only explicit original default-flow profile",
    )?;
    let mut words = [0; 27];
    let mut at = 0;
    for (name, count) in WORD_FIELDS {
        let f = r.find(n, name)?;
        need(
            f.member.kind == 10 && f.member.array == if count == 1 { 0 } else { count },
            "original water field type/array",
        )?;
        for i in 0..count {
            let v = r.number(f.clone(), i)?;
            need(v.is_finite(), "finite original water field")?;
            words[at] = v.to_bits();
            at += 1;
        }
    }
    need(at == 27, "27 original material words")?;
    Ok(words)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::authority::{Authority, Domain};
    use serde_json::json;
    fn snapshot(v: Value) -> Snapshot {
        let a = AssetBytes::new("authored-water-control", serde_json::to_vec(&v).unwrap());
        Snapshot::admit(&a, a.bytes().len() as u64, a.sha256()).unwrap()
    }
    fn scene() -> Value {
        json!({"regionMapOrigin":[320,0,240],"placements":[{"resolvedModel":MODELS[0].0,"model":{"visibleLayers":1},"offset":[400,0,160],"transformChain":[{"source":"original-control","id":1,"entity":"water","transform":null}]}]})
    }
    // Only plan arithmetic/authority is under test: no synthetic model may prepare.
    fn plan_fixture(v: Value) -> (Authority, WaterProducer) {
        let s = snapshot(v);
        let d = Domain::new();
        let a = Authority::from_snapshots(d.clone(), s.sha256(), vec![s.clone()]).unwrap();
        let p = WaterProducer {
            inner: Arc::new(Producer {
                source: a.source(),
                store: SnapshotStore::new(d).unwrap(),
                scratch: StagingBudget::new(1).unwrap(),
                selection: s.clone(),
                original: OriginalInputs {
                    models: BTreeMap::from([(MODELS[0].0.into(), s.clone())]),
                    textures: BTreeMap::new(),
                },
                shaders: ShaderInputs {
                    vertex: s.clone(),
                    pixel: s,
                },
                facts: [7; 32],
            }),
        };
        (a, p)
    }
    #[test]
    fn fixture_rebase_once_and_source_record_retained() {
        let (a, p) = plan_fixture(scene());
        let plan = p.plan().unwrap();
        assert_eq!(plan.inner.selected[0].world[3], [80., 0., -80., 1.]);
        assert_eq!(plan.inner.selected[0].record["transformChain"][0]["id"], 1);
        a.close();
        assert!(p.plan().is_err());
    }
    #[test]
    fn known_source_selection_does_not_depend_on_loaded_resources() {
        let mut v = scene();
        v["placements"][0]["resolvedModel"] = json!(MODELS[1].0);
        let (_authority, p) = plan_fixture(v);
        assert!(matches!(
            p.plan(),
            Err(Error::Invalid("missing requested original Water model"))
        ));
    }
    #[test]
    fn unrelated_nonprofile_source_does_not_require_a_snapshot() {
        let mut v = scene();
        v["placements"]
            .as_array_mut()
            .unwrap()
            .push(json!({"resolvedModel":"data/unrelated.model"}));
        let (_authority, p) = plan_fixture(v);
        assert_eq!(p.plan().unwrap().inner.selected.len(), 1);
    }
    #[test]
    fn missing_transform_not_explicit_null() {
        let mut v = scene();
        v["placements"][0]["transformChain"][0]
            .as_object_mut()
            .unwrap()
            .remove("transform");
        assert!(plan_fixture(v).1.plan().is_err());
        assert!(plan_fixture(scene()).1.plan().is_ok());
    }
    #[test]
    fn wrong_shape_offsets_mask_and_empty_chain_reject() {
        for mode in 0..4 {
            let mut v = scene();
            match mode {
                0 => v["regionMapOrigin"] = json!([1, 2]),
                1 => v["placements"][0]["offset"] = json!("bad"),
                2 => v["placements"][0]["model"]["visibleLayers"] = json!(-1),
                _ => v["placements"][0]["transformChain"] = json!([]),
            }
            assert!(plan_fixture(v).1.plan().is_err());
        }
    }
    #[test]
    fn finite_inputs_overflow_and_f32_overflow_reject() {
        for (x, offset) in [(f64::MAX, f64::MAX), (f32::MAX as f64 * 2., 0.)] {
            let mut v = scene();
            v["placements"][0]["offset"] = json!([offset, 0, 0]);
            v["placements"][0]["transformChain"][0]["transform"] = json!({"position":{"x":x,"y":0,"z":0},"orientation":{"x":0,"y":0,"z":0,"w":1},"scale":{"x":1,"y":1,"z":1}});
            assert!(plan_fixture(v).1.plan().is_err());
        }
    }
    #[test]
    fn unsupported_inherit_mode_rejects() {
        let mut v = scene();
        v["placements"][0]["transformChain"][0]["transform"] = json!({"inheritOnlyPosition":true});
        assert!(plan_fixture(v).1.plan().is_err());
    }
    #[test]
    fn different_owner_same_identity_and_content_is_not_authority() {
        let (a, p) = plan_fixture(scene());
        let plan = p.plan().unwrap();
        let b = Authority::from_snapshots(
            a.source().domain(),
            a.source().identity(),
            vec![p.inner.selection.clone()],
        )
        .unwrap();
        b.publish(1, BTreeMap::from([(plan.key().into(), plan.content())]))
            .unwrap();
        assert!(plan.check(&b.ticket(plan.key()).unwrap()).is_err());
        a.close();
        assert!(plan.check(&b.ticket(plan.key()).unwrap()).is_err());
    }
    #[test]
    fn changed_content_and_withdrawal_do_not_resurrect() {
        let (a, p) = plan_fixture(scene());
        let plan = p.plan().unwrap();
        a.publish(1, BTreeMap::from([(plan.key().into(), [8; 32])]))
            .unwrap();
        assert!(plan.check(&a.ticket(plan.key()).unwrap()).is_err());
        a.publish(2, BTreeMap::from([(plan.key().into(), plan.content())]))
            .unwrap();
        let t = a.ticket(plan.key()).unwrap();
        plan.check(&t).unwrap();
        a.publish(3, BTreeMap::new()).unwrap();
        a.publish(4, BTreeMap::from([(plan.key().into(), plan.content())]))
            .unwrap();
        assert!(plan.check(&t).is_err());
    }
    #[test]
    fn shader_names_do_not_authorize_bytes() {
        let s = snapshot(json!("DXBC"));
        assert!(
            ShaderInputs {
                vertex: s.clone(),
                pixel: s
            }
            .check()
            .is_err()
        );
    }
    #[test]
    fn source_word_profile_is_exactly_108_bytes_no_padding() {
        assert_eq!(WORD_FIELDS.iter().map(|(_, n)| n).sum::<u32>(), 27);
        assert_eq!(WORD_FIELDS.len(), 21);
    }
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
                "exact water program profile",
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
    original: OriginalInputs,
    shaders: ShaderInputs,
    facts: [u8; 32],
}
#[derive(Clone)]
pub struct WaterProducer {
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
pub struct WaterPlan {
    inner: Arc<Plan>,
}
impl WaterPlan {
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
            "water exact demand content",
        )
    }
}
struct Life {
    plan: WaterPlan,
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
    words: [u32; 27],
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
    pub fn material_words(&self) -> Result<&[u32; 27]> {
        self.life.check()?;
        Ok(&self.data.words)
    }
    pub fn unknown_material_tail(&self) -> Option<&[u32; 9]> {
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
            .ok_or(Error::Invalid("water mip index"))?;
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
pub struct WaterDraw {
    pub instance: u32,
    pub source: String,
    pub world: [[f64; 4]; 4],
    pub source_record: Value,
    geometry: GeometryView,
}
impl WaterDraw {
    pub fn geometry(&self) -> &GeometryView {
        &self.geometry
    }
}
pub struct WaterSurfaceProduct {
    life: Arc<Life>,
    draws: Vec<WaterDraw>,
    bindings: Vec<Binding>,
}
impl WaterSurfaceProduct {
    pub fn check(&self) -> Result<()> {
        self.life.check()
    }
    pub fn draws(&self) -> Result<&[WaterDraw]> {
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
            "original fluid compute output Vertex11 at coherent scene seconds",
            "current source linear depth Pixel38 and opaque scene color Pixel43",
            "source IBL34/LUT37/SH/light/shadow/exposure/frame inputs",
            "unknown trailing material record fields and runtime override selection",
            "original sampler/pass state and translated Water shaders",
        ]
    }
}
impl WaterProducer {
    pub fn new(
        source: SourceCapability,
        store: SnapshotStore,
        scratch: StagingBudget,
        selection: Snapshot,
        original: OriginalInputs,
        shaders: ShaderInputs,
    ) -> Result<Self> {
        source.check()?;
        need(store.same_domain(&source.domain()), "water same Domain")?;
        shaders.check()?;
        need(
            !original.models.is_empty()
                && original.models.len() <= MODELS.len()
                && selection.len() <= 32 * 1024 * 1024,
            "bounded water inputs",
        )?;
        let mut h = Sha256::new();
        h.update(b"source-water10/scene29-v1\0");
        h.update(selection.sha256());
        for (name, snapshot) in &original.models {
            let expected = MODELS
                .iter()
                .find(|(logical, _)| *logical == name)
                .ok_or(Error::Invalid("unproved original Water model profile"))?
                .1;
            need(
                snapshot.sha256() == parse_sha(expected)?,
                "original water model logical-name/hash binding",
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
                "logical water source name",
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
                original,
                shaders,
                facts,
            }),
        })
    }
    pub fn plan(&self) -> Result<WaterPlan> {
        self.inner.source.check()?;
        let value: Value = serde_json::from_slice(self.inner.selection.bytes())
            .map_err(|_| Error::Invalid("water selection JSON"))?;
        let origin = vector(req(&value, "regionMapOrigin")?)?;
        let rows = req(&value, "placements")?
            .as_array()
            .ok_or(Error::Invalid("water placements"))?;
        need(rows.len() <= 100_000, "placement bound")?;
        let mut selected = vec![];
        for (index, row) in rows.iter().enumerate() {
            let source = text(row, "resolvedModel")?.to_ascii_lowercase();
            // Source selection is independent of which resources were loaded.
            // Missing a requested known model must never become an implicit
            // three-draw subset of the six-draw source scene.
            if !MODELS.iter().any(|(logical, _)| *logical == source) {
                continue;
            }
            need(
                self.inner.original.models.contains_key(&source),
                "missing requested original Water model",
            )?;
            let chain = req(row, "transformChain")?
                .as_array()
                .ok_or(Error::Invalid("source transform chain"))?;
            need(!chain.is_empty() && chain.len() <= 64, "water chain bound")?;
            let mut world = terrain::chain_world(&chain[..])?;
            let offset = vector(req(row, "offset")?)?;
            for i in 0..3 {
                world[3][i] += offset[i] - origin[i];
            }
            need(
                world
                    .iter()
                    .flatten()
                    .all(|x| x.is_finite() && (*x as f32).is_finite()),
                "finite composed water world",
            )?;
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
            "water instance bound",
        )?;
        self.inner.source.check()?;
        Ok(WaterPlan {
            inner: Arc::new(Plan {
                producer: self.inner.clone(),
                selected,
                key: "water/scene29-selected".into(),
                content: self.inner.facts,
            }),
        })
    }
    pub fn prepare(&self, plan: WaterPlan, ticket: Ticket) -> Result<WaterSurfaceProduct> {
        need(
            Arc::ptr_eq(&plan.inner.producer, &self.inner),
            "foreign water plan",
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
            need(m.meshes.len() == 1, "one source Water mesh profile")?;
            let m = &m.meshes[0];
            need(
                !m.skinned && m.groups.len() == 1,
                "static single-group water profile",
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
                "original raw20 water declaration",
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
                    "original Water material map binding",
                )?;
            }
            need(
                group.first_index as usize + group.index_count as usize <= m.indices.len()
                    && group.index_count % 3 == 0,
                "water group range",
            )?;
            let root = r.root();
            let meshes = array(&mut r, root, "Meshes")?;
            need(meshes.len() == 1, "original material mesh join")?;
            let materials = array(&mut r, meshes[0], "MaterialBindings")?;
            let binding = *materials
                .get(group.material as usize)
                .ok_or(Error::Invalid("water material index"))?;
            let mat = object(&mut r, binding, "Material")?;
            let ext = object(&mut r, mat, "ExtendedData")?;
            let words = original_material(&mut r, ext)?;
            decoded_bytes = decoded_bytes
                .checked_add(
                    m.raw_vertices.bytes().len() + m.indices.len() * 4 + m.vertices.len() * 20,
                )
                .ok_or(Error::Invalid("water geometry bytes"))?;
            need(
                decoded_bytes <= 128 * 1024 * 1024,
                "water shared geometry bound",
            )?;
            let mut h = Sha256::new();
            h.update(b"source-water-geometry10/v1\0");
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
                        words,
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
                        "finite transformed water positions",
                    )?;
                }
            }
        }
        let names = [FLOW, MAPS[0].1, MAPS[1].1, MAPS[2].1];
        let mut total = 0u64;
        for name in names {
            let s = self
                .inner
                .original
                .textures
                .get(name)
                .ok_or(Error::Invalid("required water texture"))?;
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
            let tag = if name == FLOW { 62 } else { 61 };
            need(t.source_format == tag, "exact water texture/view format")?;
            need(
                t.source_view_format()?.dxgi_format() == if tag == 62 { 78 } else { 77 },
                "typed water format association",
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
                    .map_err(|_| Error::Invalid("water payload size"))?;
                let mut b = Arc::<[u8]>::new_uninit_slice(n);
                let target = Arc::get_mut(&mut b).unwrap();
                let mut at = 0;
                for mip in &decoded[name].mips {
                    for value in mip.bytes.iter() {
                        target[at].write(*value);
                        at += 1;
                    }
                }
                need(at == n, "complete Water payload initialization")?;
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
            draws.push(WaterDraw {
                instance: instance.index,
                source: instance.source.clone(),
                world: instance.world,
                source_record: instance.record.clone(),
                geometry: GeometryView {
                    data: g.clone(),
                    life: life.clone(),
                },
            });
        }
        need(!draws.is_empty(), "no visible selected water")?;
        let bindings = [
            (Stage::Vertex, 10, FLOW),
            (Stage::Pixel, 13, FLOW),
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
        Ok(WaterSurfaceProduct {
            life,
            draws,
            bindings,
        })
    }
}
