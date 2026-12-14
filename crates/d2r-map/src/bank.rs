//! Source Standard/raw20 CPU products; retained adapter admission, not a seed generator.
use crate::{
    authority::{AssetSpec, Pin, SnapshotStore, SourceCapability, Ticket, parse_sha},
    bank_geometry::{BankGeometryStore, GeometryLimits, PhysicalModel},
    encoded,
    snapshot::Snapshot,
    terrain::{self, SceneInput},
};
use d2r_assets::{model::RawVertexStream, source::AssetBytes, texture};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
pub const MAX_STAGING_BYTES: u64 = 256 * 1024 * 1024;
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("authority: {0}")]
    Authority(#[from] crate::authority::Error),
    #[error("source metadata: {0}")]
    Metadata(#[from] encoded::Error),
    #[error("source scene: {0}")]
    Scene(#[from] terrain::Error),
    #[error("original decoder: {0}")]
    Asset(#[from] d2r_assets::Error),
    #[error("original model {logical} SHA {sha}: {message}")]
    Model {
        logical: String,
        sha: String,
        message: String,
    },
    #[error("bank staging budget unavailable")]
    Staging,
    #[error("unsupported bank input: {0}")]
    Invalid(&'static str),
}
pub type Result<T> = std::result::Result<T, Error>;
#[cfg(test)]
use d2r_assets::model;
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Profile {
    Standard,
    Foliage,
}
impl Profile {
    fn family(self) -> &'static str {
        match self {
            Self::Standard => "StandardMaterial",
            Self::Foliage => "FoliageMaterial",
        }
    }
    fn prefix(self) -> &'static str {
        match self {
            Self::Standard => "bank",
            Self::Foliage => "foliage",
        }
    }
    fn stride(self) -> u32 {
        match self {
            Self::Standard => 20,
            Self::Foliage => 24,
        }
    }
    fn maps(self) -> &'static [(u32, &'static str)] {
        match self {
            Self::Standard => &[
                (10, "AlbedoTexture"),
                (11, "NormalTexture"),
                (12, "ORMTexture"),
            ],
            Self::Foliage => &[
                (10, "AlbedoTexture"),
                (11, "NormalTexture"),
                (12, "ORMTexture"),
                (13, "BackscatterTexture"),
            ],
        }
    }
    fn formats(self) -> &'static [u32] {
        match self {
            Self::Standard => &[61, 62],
            Self::Foliage => &[61, 62, 63],
        }
    }
}
/// Descriptive exact source records, not native biome membership or an admission permit.
#[derive(Clone, Debug, Serialize)]
pub struct SourceLineage {
    pub assembly_sha256: [u8; 32],
    pub placement_index: u32,
    pub placement: Value,
    pub model: Value,
    pub transform_chain: Value,
    pub material_records: Vec<Value>,
    pub declared_biomes: Vec<DeclaredBiome>,
}
#[derive(Clone, Debug, Serialize)]
pub struct DeclaredBiome {
    pub assembly_index: u32,
    pub record: Value,
}
fn need(ok: bool, s: &'static str) -> Result<()> {
    if ok { Ok(()) } else { Err(Error::Invalid(s)) }
}
fn req<'a>(v: &'a Value, k: &str) -> Result<&'a Value> {
    v.as_object()
        .and_then(|v| v.get(k))
        .ok_or(Error::Invalid("required source field"))
}
fn text<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    req(v, k)?.as_str().ok_or(Error::Invalid("source string"))
}
fn list<'a>(v: &'a Value, k: &str) -> Result<&'a Vec<Value>> {
    req(v, k)?.as_array().ok_or(Error::Invalid("source array"))
}
fn num(v: &Value) -> Result<f64> {
    v.as_f64()
        .filter(|v| v.is_finite())
        .ok_or(Error::Invalid("finite source number"))
}
fn vec3(v: &Value) -> Result<[f64; 3]> {
    let a = v.as_array().ok_or(Error::Invalid("source vector"))?;
    need(a.len() == 3, "vector count")?;
    Ok([num(&a[0])?, num(&a[1])?, num(&a[2])?])
}
fn uint(v: &Value, k: &str) -> Result<u32> {
    req(v, k)?
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .ok_or(Error::Invalid("source uint"))
}
fn hex(b: impl AsRef<[u8]>) -> String {
    b.as_ref().iter().map(|v| format!("{v:02x}")).collect()
}
fn logical(s: &str) -> Result<()> {
    need(
        s.starts_with("data/")
            && s.is_ascii()
            && s == s.to_ascii_lowercase()
            && !s.contains('\\')
            && !s.split('/').any(|x| x.is_empty() || x == ".." || x == "."),
        "canonical logical asset name",
    )
}
#[derive(Clone)]
pub struct OriginalInputs {
    pub models: BTreeMap<String, Snapshot>,
    pub textures: BTreeMap<String, Snapshot>,
}
struct Scratch {
    capacity: u64,
    used: AtomicU64,
    peak: AtomicU64,
}
#[derive(Clone)]
pub struct StagingBudget {
    inner: Arc<Scratch>,
}
pub(crate) struct Permit {
    inner: Arc<Scratch>,
    bytes: u64,
}
impl Drop for Permit {
    fn drop(&mut self) {
        self.inner.used.fetch_sub(self.bytes, Ordering::AcqRel);
    }
}
impl StagingBudget {
    pub fn new(capacity: u64) -> Result<Self> {
        need(capacity <= MAX_STAGING_BYTES, "staging policy cap")?;
        Ok(Self {
            inner: Arc::new(Scratch {
                capacity,
                used: AtomicU64::new(0),
                peak: AtomicU64::new(0),
            }),
        })
    }
    pub fn used(&self) -> u64 {
        self.inner.used.load(Ordering::Acquire)
    }
    pub fn peak(&self) -> u64 {
        self.inner.peak.load(Ordering::Acquire)
    }
    pub(crate) fn acquire(&self, bytes: u64) -> Result<Permit> {
        let mut old = self.used();
        loop {
            let n = old
                .checked_add(bytes)
                .filter(|n| *n <= self.inner.capacity)
                .ok_or(Error::Staging)?;
            match self
                .inner
                .used
                .compare_exchange_weak(old, n, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => {
                    self.inner.peak.fetch_max(n, Ordering::AcqRel);
                    return Ok(Permit {
                        inner: self.inner.clone(),
                        bytes,
                    });
                }
                Err(n) => old = n,
            }
        }
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct Exclusion {
    pub instance: u32,
    pub source: String,
    pub part: String,
    pub reason: String,
}
#[derive(Clone)]
struct Selection {
    instance: u32,
    entity: String,
    source: String,
    part: Value,
    audit: Value,
    mesh: Snapshot,
    world: [[f64; 4]; 4],
    normal: [[f64; 3]; 3],
    sign: f32,
    lineage: Option<Arc<SourceLineage>>,
}
struct Producer {
    source: SourceCapability,
    store: SnapshotStore,
    scratch: StagingBudget,
    input: SceneInput,
    original: OriginalInputs,
    facts: [u8; 32],
    profile: Profile,
    riverbank_ownership: bool,
    geometry_store: BankGeometryStore,
}
#[derive(Clone)]
pub struct BankProducer {
    inner: Arc<Producer>,
}
struct Plan {
    producer: Arc<Producer>,
    key: String,
    content: [u8; 32],
    selected: Vec<Selection>,
    excluded: Vec<Exclusion>,
    order: BTreeMap<(u32, String, String), usize>,
}
#[derive(Clone)]
pub struct BankPlan {
    inner: Arc<Plan>,
}
impl BankPlan {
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
            "bank demand content",
        )
    }
}
struct Life {
    plan: BankPlan,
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
    model: Arc<PhysicalModel>,
    mesh: usize,
    group: [u32; 3],
}
#[derive(Clone)]
pub struct GeometryView {
    data: Arc<Geometry>,
    life: Arc<Life>,
}
/// Already-acquired immutable physical data, not a current source or draw permit.
/// Cloning retains the complete accounted model. No unleased RawVertexStream escapes.
#[derive(Clone)]
pub struct RawGeometryLease {
    model: Arc<PhysicalModel>,
    mesh: usize,
}
impl RawGeometryLease {
    fn stream(&self) -> &RawVertexStream {
        &self.model.meshes[self.mesh].raw_vertices
    }
    pub fn bytes(&self) -> &[u8] {
        self.stream().bytes()
    }
    pub fn shared_bytes(&self) -> LeasedVertexBytes {
        LeasedVertexBytes { raw: self.clone() }
    }
    pub fn count(&self) -> u32 {
        self.stream().count()
    }
    pub fn stride(&self) -> u32 {
        self.stream().stride()
    }
    pub fn fields(&self) -> &[d2r_assets::model::RawVertexField] {
        self.stream().fields()
    }
    pub fn source_contiguous(&self) -> bool {
        self.stream().source_contiguous()
    }
    pub fn row(&self, index: u32) -> d2r_assets::Result<&[u8]> {
        self.stream().row(index)
    }
    pub fn field(&self, name: &str) -> d2r_assets::Result<&d2r_assets::model::RawVertexField> {
        self.stream().field(name)
    }
    pub fn attribute_bytes(&self, index: u32, name: &str) -> d2r_assets::Result<&[u8]> {
        self.stream().attribute_bytes(index, name)
    }
    pub fn attribute(&self, index: u32, name: &str) -> d2r_assets::Result<Vec<f32>> {
        self.stream().attribute(index, name)
    }
}
/// Zero-copy byte export whose private owner cannot be separated from accounting.
/// Slice copies are caller allocations; this type never returns a naked byte Arc.
#[derive(Clone)]
pub struct LeasedVertexBytes {
    raw: RawGeometryLease,
}
impl std::ops::Deref for LeasedVertexBytes {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        self.raw.bytes()
    }
}
/// Selected original material facts, retaining this view's own live source authority.
/// No shader variant, constant bank or readiness follows from these source records.
#[derive(Clone)]
pub struct MaterialFactsView {
    geometry: GeometryView,
}
impl MaterialFactsView {
    pub fn model(&self) -> Result<&crate::bank_material::ModelMaterialFacts> {
        self.geometry.life.check()?;
        Ok(&self.geometry.data.model.materials)
    }
    pub fn selected(&self) -> Result<&crate::bank_material::MaterialNode> {
        self.model()?
            .binding(self.geometry.data.mesh, self.geometry.data.group[2])
    }
    pub fn source_sha256(&self) -> [u8; 32] {
        self.geometry.source_sha256()
    }
    pub fn mesh_index(&self) -> usize {
        self.geometry.data.mesh
    }
    pub fn material_index(&self) -> u32 {
        self.geometry.data.group[2]
    }
    /// Physical facts identity only; not a current source permit.
    pub fn same_model_allocation(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.geometry.data.model, &other.geometry.data.model)
    }
}
impl GeometryView {
    pub fn id(&self) -> [u8; 32] {
        self.data.id
    }
    pub fn source_sha256(&self) -> [u8; 32] {
        self.data.source_sha
    }
    pub fn vertex_scale(&self) -> f32 {
        self.data.model.meshes[self.data.mesh].vertex_scale
    }
    /// Original first topology group: first index, index count, material index.
    /// Retained scene importer keeps first(source, part); not whole-mesh coverage.
    pub fn topology_group(&self) -> [u32; 3] {
        self.data.group
    }
    /// Check this view's current authority before acquiring physical data.
    /// The returned lease can retain bytes after revocation, but cannot authorize a draw.
    pub fn raw(&self) -> Result<RawGeometryLease> {
        self.life.check()?;
        Ok(RawGeometryLease {
            model: self.data.model.clone(),
            mesh: self.data.mesh,
        })
    }
    pub fn material_facts(&self) -> Result<MaterialFactsView> {
        self.life.check()?;
        let view = MaterialFactsView {
            geometry: self.clone(),
        };
        view.selected()?;
        Ok(view)
    }
    pub fn indices(&self) -> Result<&[u32]> {
        self.life.check()?;
        let start = self.data.group[0] as usize;
        Ok(&self.data.model.meshes[self.data.mesh].indices
            [start..start + self.data.group[1] as usize])
    }
    /// Entire original topology, shared separately from selected first-group draw range.
    pub fn source_indices(&self) -> Result<&[u32]> {
        self.life.check()?;
        Ok(&self.data.model.meshes[self.data.mesh].indices)
    }
    pub fn same_allocation(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.data.model, &other.data.model) && self.data.mesh == other.data.mesh
    }
    /// Physical payload identity independent of instance/group/material/profile.
    /// Descriptive only; raw access still requires this view's own live owner.
    pub fn physical_id(&self) -> [u8; 32] {
        self.data.model.meshes[self.data.mesh].physical_id
    }
    pub fn source_groups(&self) -> Result<&[d2r_assets::model::TopologyGroup]> {
        self.life.check()?;
        Ok(&self.data.model.meshes[self.data.mesh].groups)
    }
    pub fn source_bone_names(&self) -> Result<&[String]> {
        self.life.check()?;
        Ok(&self.data.model.meshes[self.data.mesh].bone_names)
    }
}
struct Image {
    id: [u8; 32],
    declaration: Value,
    ranges: Vec<std::ops::Range<usize>>,
    source_sha: [u8; 32],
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
        self.data.source_sha
    }
    pub fn descriptor(&self) -> &Value {
        &self.data.declaration
    }
    pub fn mip_count(&self) -> usize {
        self.data.ranges.len()
    }
    pub fn mip(&self, n: usize) -> Result<&[u8]> {
        self.life.check()?;
        let r = self.data.ranges.get(n).ok_or(Error::Invalid("mip index"))?;
        Ok(&self.life.pin.snapshot(self.data.id)?.bytes()[r.clone()])
    }
    pub fn same_allocation(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.data, &other.data)
    }
}
pub struct MaterialBinding {
    pub slot: u32,
    pub logical_name: String,
    image: ImageView,
}
impl MaterialBinding {
    pub fn image(&self) -> &ImageView {
        &self.image
    }
}
pub struct BankDraw {
    pub instance: u32,
    pub entity: String,
    pub source: String,
    pub part: String,
    pub world: [[f64; 4]; 4],
    pub normal: [[f64; 3]; 3],
    pub determinant_sign: f32,
    geometry: GeometryView,
    materials: Vec<MaterialBinding>,
    lineage: Option<Arc<SourceLineage>>,
}
impl BankDraw {
    pub fn geometry(&self) -> &GeometryView {
        &self.geometry
    }
    pub fn materials(&self) -> &[MaterialBinding] {
        &self.materials
    }
    pub fn source_lineage(&self) -> Option<&SourceLineage> {
        self.lineage.as_deref()
    }
}
pub struct BankProduct {
    life: Arc<Life>,
    draws: Vec<BankDraw>,
    excluded: Vec<Exclusion>,
}
impl BankProduct {
    // A scene adapter may inspect retained producer facts, but cannot mint a
    // replacement source, ticket or ReadyWindow. Keep this port crate-private.
    pub(crate) fn scene_context(&self) -> Result<(&SceneInput, SourceCapability, Ticket)> {
        self.check()?;
        need(
            self.life.plan.inner.producer.profile == Profile::Standard,
            "Standard scene profile",
        )?;
        let p = &self.life.plan.inner.producer;
        Ok((&p.input, p.source.clone(), self.life.ticket.clone()))
    }
    pub(crate) fn riverbank_context(&self) -> Result<(&SceneInput, SourceCapability, Ticket)> {
        self.check()?;
        let p = &self.life.plan.inner.producer;
        need(p.riverbank_ownership, "Selection29 riverbank profile")?;
        Ok((&p.input, p.source.clone(), self.life.ticket.clone()))
    }
    pub(crate) fn scene_records(&self, instance: u32, part: &str) -> Result<(&Value, &Value)> {
        self.check()?;
        let s = self
            .life
            .plan
            .inner
            .selected
            .iter()
            .find(|s| {
                s.instance == instance && s.part.get("name").and_then(Value::as_str) == Some(part)
            })
            .ok_or(Error::Invalid("retained bank selection"))?;
        Ok((&s.part, &s.audit))
    }
    pub(crate) fn scene_original_model(&self, name: &str) -> Result<&Snapshot> {
        self.check()?;
        self.life
            .plan
            .inner
            .producer
            .original
            .models
            .get(name)
            .ok_or(Error::Invalid("missing scene original model catalog entry"))
    }
    pub fn check(&self) -> Result<()> {
        self.life.check()
    }
    pub fn draws(&self) -> Result<&[BankDraw]> {
        self.check()?;
        Ok(&self.draws)
    }
    pub fn exclusions(&self) -> &[Exclusion] {
        &self.excluded
    }
    pub fn pin(&self) -> Result<Pin> {
        self.check()?;
        Ok(self.life.pin.clone())
    }
}
fn determinant(m: [[f64; 4]; 4]) -> f64 {
    m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
}
impl BankProducer {
    pub fn with_geometry_store(
        source: SourceCapability,
        store: SnapshotStore,
        scratch: StagingBudget,
        input: SceneInput,
        original: OriginalInputs,
        geometry_store: BankGeometryStore,
    ) -> Result<Self> {
        Self::with_profile_geometry(
            source,
            store,
            scratch,
            input,
            original,
            Profile::Standard,
            &[],
            geometry_store,
        )
    }
    /// Crate-private: only the sealed ExactCaseAliases adapter chooses this mode.
    pub(crate) fn for_riverbank(
        source: SourceCapability,
        store: SnapshotStore,
        scratch: StagingBudget,
        input: SceneInput,
        original: OriginalInputs,
        profile: Profile,
        extra_facts: &[[u8; 32]],
        geometry_store: BankGeometryStore,
    ) -> Result<Self> {
        let mut p = Self::with_profile_geometry(
            source,
            store,
            scratch,
            input,
            original,
            profile,
            extra_facts,
            geometry_store,
        )?;
        let inner = Arc::get_mut(&mut p.inner).ok_or(Error::Invalid("new scene owner"))?;
        inner.riverbank_ownership = true;
        let mut h = Sha256::new();
        h.update(b"selection29-anchor27-riverbank37/v1\0");
        h.update(inner.facts);
        inner.facts = h.finalize().into();
        Ok(p)
    }
    pub fn geometry_store(&self) -> BankGeometryStore {
        self.inner.geometry_store.clone()
    }
    pub fn new(
        source: SourceCapability,
        store: SnapshotStore,
        scratch: StagingBudget,
        input: SceneInput,
        original: OriginalInputs,
    ) -> Result<Self> {
        Self::with_profile(
            source,
            store,
            scratch,
            input,
            original,
            Profile::Standard,
            &[],
        )
    }
    pub(crate) fn with_profile(
        source: SourceCapability,
        store: SnapshotStore,
        scratch: StagingBudget,
        input: SceneInput,
        original: OriginalInputs,
        profile: Profile,
        extra_facts: &[[u8; 32]],
    ) -> Result<Self> {
        let geometry_store = BankGeometryStore::new(store.clone(), GeometryLimits::default())?;
        Self::with_profile_geometry(
            source,
            store,
            scratch,
            input,
            original,
            profile,
            extra_facts,
            geometry_store,
        )
    }
    fn with_profile_geometry(
        source: SourceCapability,
        store: SnapshotStore,
        scratch: StagingBudget,
        input: SceneInput,
        original: OriginalInputs,
        profile: Profile,
        extra_facts: &[[u8; 32]],
        geometry_store: BankGeometryStore,
    ) -> Result<Self> {
        source.check()?;
        need(
            geometry_store.matches(&store),
            "geometry store/domain incarnation",
        )?;
        need(
            store.same_domain(&source.domain()) && source.identity() == input.assembly.sha256(),
            "source/store/assembly",
        )?;
        need(
            !input.catalogs.is_empty()
                && input.catalogs.len() <= 32
                && original.models.len() <= 4096
                && original.textures.len() <= 4096,
            "source input count",
        )?;
        let mut h = Sha256::new();
        h.update(b"d2r-map/standard-bank08/v1\0");
        if profile == Profile::Foliage {
            h.update(b"fixed-foliage09/v1\0");
            for sha in extra_facts {
                h.update(sha);
            }
        }
        h.update(terrain::source_facts(&input));
        for (kind, assets) in [(b'm', &original.models), (b't', &original.textures)] {
            for (name, s) in assets {
                logical(name)?;
                h.update([kind]);
                h.update((name.len() as u64).to_le_bytes());
                h.update(name);
                h.update(s.len().to_le_bytes());
                h.update(s.sha256());
            }
        }
        Ok(Self {
            inner: Arc::new(Producer {
                source,
                store,
                scratch,
                input,
                original,
                facts: h.finalize().into(),
                profile,
                riverbank_ownership: false,
                geometry_store,
            }),
        })
    }
    pub fn plan(&self, x: i32, z: i32) -> Result<BankPlan> {
        self.inner.source.check()?;
        need(
            x >= 0 && z >= 0 && x <= 1_048_576 && z <= 1_048_576 && x % 16 == 0 && z % 16 == 0,
            "supported bank window",
        )?;
        let input = &self.inner.input;
        let a = encoded::parse_json(input.assembly.bytes())?;
        let anchor = encoded::parse_json(input.anchor.bytes())?;
        let av = list(&anchor, "anchor")?;
        need(av.len() >= 3, "anchor")?;
        let anchor = [num(&av[0])?, num(&av[1])?, num(&av[2])?];
        let mut parts: BTreeMap<String, Vec<(Value, Snapshot)>> = BTreeMap::new();
        let mut audits = BTreeMap::new();
        let mut seen = BTreeSet::new();
        for cat in &input.catalogs {
            let asset = encoded::parse_json(cat.assets.bytes())?;
            let inv = encoded::parse_json(cat.materials.bytes())?;
            for p in list(&asset, "parts")? {
                let key = (text(p, "source")?.to_owned(), text(p, "name")?.to_owned());
                if seen.insert(key.clone()) {
                    parts
                        .entry(key.0)
                        .or_default()
                        .push((p.clone(), cat.mesh.clone()));
                }
            }
            for row in list(&inv, "records")? {
                audits
                    .entry(text(row, "source")?.to_owned())
                    .or_insert_with(|| row.clone());
            }
        }
        let places = list(&a, "placements")?;
        let rooms = list(&a, "roomGround")?;
        let biomes = if self.inner.profile == Profile::Foliage {
            Some(list(&a, "biomes")?)
        } else {
            None
        };
        need(places.len() + rooms.len() <= 200_000, "scene count")?;
        let mut selected = Vec::new();
        let mut excluded = Vec::new();
        let mut order = BTreeMap::new();
        for (instance, p) in places.iter().chain(rooms).enumerate() {
            self.inner.source.check()?;
            let offset = vec3(req(p, "offsetWorld")?)?;
            let in_window = if self.inner.riverbank_ownership {
                let owner = list(p, "retainedWindowOwner")?;
                need(owner.len() == 2, "riverbank window owner")?;
                owner[0].as_i64() == Some(x as i64) && owner[1].as_i64() == Some(z as i64)
            } else {
                (offset[0] / 160.).floor() * 16. == x as f64
                    && (offset[2] / 160.).floor() * 16. == z as f64
            };
            if !in_window {
                continue;
            }
            let room = instance >= places.len();
            let model = text(p, if room { "model" } else { "resolvedModel" })?;
            let pp = parts
                .get(model)
                .ok_or(Error::Invalid("missing model parts"))?;
            let audit = audits
                .get(model)
                .ok_or(Error::Invalid("missing material audit"))?;
            let mut world = terrain::identity();
            let entity;
            if room {
                let scale = vec3(req(p, "scale")?)?;
                for i in 0..3 {
                    world[i][i] = scale[i]
                }
                entity = "Original room ground".to_owned();
            } else {
                let chain = list(p, "transformChain")?;
                need(!chain.is_empty() && chain.len() <= 128, "transform chain")?;
                world = terrain::chain_world(&chain[..])?;
                entity = text(chain.last().unwrap(), "entity")?.to_owned();
            }
            for i in 0..3 {
                world[3][i] += offset[i]
            }
            if !room {
                let kind = req(req(p, "placement")?, "kind")?;
                need(kind.is_null() || kind.is_string(), "placement kind")?;
                if kind == "preset" {
                    for i in 0..3 {
                        world[3][i] += anchor[i]
                    }
                }
            }
            need(
                world.iter().flatten().all(|v| v.is_finite()),
                "finite composed world",
            )?;
            let normal = terrain::normal(world)?;
            let det = determinant(world);
            need(det.is_finite() && det != 0., "world determinant")?;
            let mask = if room {
                u32::MAX
            } else {
                uint(req(p, "model")?, "visibleLayers")?
            };
            for (part, mesh) in pp {
                if uint(part, "renderLayer")? & mask == 0 {
                    continue;
                }
                let name = text(part, "name")?;
                let next = order.len();
                order.insert((instance as u32, model.to_owned(), name.to_owned()), next);
                let mut count = 0;
                let mut standard = true;
                for m in list(audit, "materials")? {
                    if text(m, "mesh")? != name {
                        continue;
                    }
                    count += 1;
                    let t = req(m, "technique")?;
                    need(t.is_null() || t.is_string(), "material technique")?;
                    standard &= t == self.inner.profile.family();
                }
                if count == 0 || !standard {
                    excluded.push(Exclusion {
                        instance: instance as u32,
                        source: model.into(),
                        part: name.into(),
                        reason: "separate or mixed material family".into(),
                    });
                    continue;
                }
                selected.push(Selection {
                    instance: instance as u32,
                    entity: entity.clone(),
                    source: model.into(),
                    part: part.clone(),
                    audit: audit.clone(),
                    mesh: mesh.clone(),
                    world,
                    normal,
                    sign: if det > 0. { 1. } else { -1. },
                    lineage: if let Some(biomes) = biomes {
                        need(!room, "foliage room ground source lineage unsupported")?;
                        let chain = list(p, "transformChain")?;
                        let source_names = chain
                            .iter()
                            .map(|v| text(v, "source"))
                            .collect::<Result<BTreeSet<_>>>()?;
                        let declared_biomes = biomes
                            .iter()
                            .enumerate()
                            .filter_map(|(i, v)| match text(v, "source") {
                                Ok(source) if source_names.contains(source) => {
                                    Some(Ok(DeclaredBiome {
                                        assembly_index: i as u32,
                                        record: v.clone(),
                                    }))
                                }
                                Ok(_) => None,
                                Err(e) => Some(Err(e)),
                            })
                            .collect::<Result<Vec<_>>>()?;
                        Some(Arc::new(SourceLineage {
                            assembly_sha256: input.assembly.sha256(),
                            placement_index: instance as u32,
                            placement: req(p, "placement")?.clone(),
                            model: req(p, "model")?.clone(),
                            transform_chain: req(p, "transformChain")?.clone(),
                            material_records: list(audit, "materials")?
                                .iter()
                                .filter(|m| m.get("mesh").and_then(Value::as_str) == Some(name))
                                .cloned()
                                .collect(),
                            declared_biomes,
                        }))
                    } else {
                        None
                    },
                });
            }
        }
        need(
            selected.len() + excluded.len() <= 20_000,
            "window draw count",
        )?;
        let mut h = Sha256::new();
        h.update(self.inner.facts);
        h.update(x.to_le_bytes());
        h.update(z.to_le_bytes());
        Ok(BankPlan {
            inner: Arc::new(Plan {
                producer: self.inner.clone(),
                key: format!("{}/{x}-{z}", self.inner.profile.prefix()),
                content: h.finalize().into(),
                selected,
                excluded,
                order,
            }),
        })
    }
    pub fn prepare(&self, plan: BankPlan, ticket: Ticket) -> Result<BankProduct> {
        need(
            Arc::ptr_eq(&self.inner, &plan.inner.producer),
            "foreign bank plan",
        )?;
        plan.check(&ticket)?;
        let mut models = BTreeMap::new();
        let mut geometries = BTreeMap::new();
        let mut pending = Vec::new();
        let mut excluded = plan.inner.excluded.clone();
        let mut total_raw = 0usize;
        for s in &plan.inner.selected {
            plan.check(&ticket)?;
            let part = text(&s.part, "name")?;
            if !models.contains_key(&s.source) {
                let source = self
                    .inner
                    .original
                    .models
                    .get(&s.source)
                    .ok_or(Error::Invalid("missing original model snapshot"))?;
                need(
                    source.sha256() == parse_sha(text(&s.audit, "sourceSHA256")?)?,
                    "original model hash",
                )?;
                let physical = self
                    .inner
                    .geometry_store
                    .get(source, &s.source, || plan.check(&ticket))?;
                models.insert(s.source.clone(), physical);
            }
            let (mesh_index, m) = models[&s.source]
                .meshes
                .iter()
                .enumerate()
                .find(|(_, m)| m.name == part)
                .ok_or(Error::Invalid("original model part"))?;
            if m.raw_vertices.stride() != self.inner.profile.stride() {
                excluded.push(Exclusion {
                    instance: s.instance,
                    source: s.source.clone(),
                    part: part.into(),
                    reason: "separate vertex layout".into(),
                });
                continue;
            }
            validate_profile_raw(&m.raw_vertices, self.inner.profile)?;
            need(!m.skinned, "skinned Standard bank unsupported")?;
            need(
                uint(&s.part, "renderLayer")? == m.render_layer,
                "original/import render layer",
            )?;
            let group = m
                .groups
                .first()
                .ok_or(Error::Invalid("original topology group"))?;
            let facts = &models[&s.source].materials;
            let material = facts.binding(mesh_index, group.material)?;
            need(
                facts.root.u32("modelType")?.map(u64::from)
                    == Some(uint(&s.audit, "modelType")? as u64),
                "original root modelType/catalog join",
            )?;
            let catalog_material = list(&s.audit, "materials")?
                .iter()
                .find(|row| {
                    row.get("mesh").and_then(Value::as_str) == Some(part)
                        && row.get("material").and_then(Value::as_str)
                            == Some(material.name.as_str())
                })
                .ok_or(Error::Invalid("original selected material/catalog join"))?;
            let technique = material
                .extended
                .unique("technique")?
                .ok_or(Error::Invalid("missing original material technique"))?;
            need(
                technique.kind() == 8 && technique.array_count() == 0,
                "original material technique type",
            )?;
            need(
                technique.text() == catalog_material.get("technique").and_then(Value::as_str),
                "original material technique/catalog join",
            )?;
            let group_end = (group.first_index as usize)
                .checked_add(group.index_count as usize)
                .filter(|n| *n <= m.indices.len())
                .ok_or(Error::Invalid("topology group range"))?;
            let source_indices = &m.indices[group.first_index as usize..group_end];
            let gi = (s.source.clone(), part.to_owned());
            if !geometries.contains_key(&gi) {
                let ii = req(&s.part, "indices")?;
                need(text(ii, "type")? == "uint32", "source index type")?;
                let offset = uint(ii, "offset")? as usize;
                let count = uint(ii, "count")? as usize;
                let end = offset
                    .checked_add(
                        count
                            .checked_mul(4)
                            .ok_or(Error::Invalid("index overflow"))?,
                    )
                    .filter(|n| *n <= s.mesh.bytes().len())
                    .ok_or(Error::Invalid("index range"))?;
                let parity = count == source_indices.len()
                    && s.mesh.bytes()[offset..end]
                        .chunks_exact(4)
                        .zip(source_indices)
                        .all(|(b, i)| u32::from_le_bytes(b.try_into().unwrap()) == *i);
                if !parity {
                    let first = s.mesh.bytes()[offset..end]
                        .chunks_exact(4)
                        .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
                        .zip(source_indices)
                        .enumerate()
                        .find(|(_, (a, b))| a != *b);
                    return Err(Error::Model {
                        logical: s.source.clone(),
                        sha: hex(self.inner.original.models[&s.source].sha256()),
                        message: format!(
                            "original/import topology parity part={part} importedCount={count} originalGroupCount={} first={first:?}",
                            source_indices.len()
                        ),
                    });
                }
                total_raw = total_raw
                    .checked_add(m.raw_vertices.bytes().len() + m.indices.len() * 4)
                    .ok_or(Error::Invalid("geometry bytes"))?;
                need(total_raw <= 128 * 1024 * 1024, "window geometry bound")?;
                let source_sha = self.inner.original.models[&s.source].sha256();
                let mut h = Sha256::new();
                h.update(if self.inner.profile == Profile::Standard {
                    b"original-bank20-geometry08/v1\0".as_slice()
                } else {
                    b"original-foliage24-geometry09/v1\0".as_slice()
                });
                h.update(source_sha);
                h.update((part.len() as u64).to_le_bytes());
                h.update(part);
                h.update(m.raw_vertices.bytes());
                for i in m.indices.iter() {
                    h.update(i.to_le_bytes())
                }
                geometries.insert(
                    gi.clone(),
                    Arc::new(Geometry {
                        id: h.finalize().into(),
                        source_sha,
                        model: models[&s.source].clone(),
                        mesh: mesh_index,
                        group: [group.first_index, group.index_count, group.material],
                    }),
                );
            }
            let maps = match s.part.get("materialMaps") {
                None => None,
                Some(v) => Some(v.as_object().ok_or(Error::Invalid("materialMaps object"))?),
            };
            let mut bindings = Vec::new();
            let mut missing = false;
            for &(slot, usage) in self.inner.profile.maps() {
                if let Some(path) = maps.and_then(|m| m.get(usage)) {
                    let path = path
                        .as_str()
                        .ok_or(Error::Invalid("material map logical name"))?;
                    let name = path.to_ascii_lowercase();
                    logical(&name)?;
                    need(
                        group
                            .texture_maps
                            .get(usage)
                            .map(|v| v.replace('\\', "/").to_ascii_lowercase())
                            .as_deref()
                            == Some(name.as_str()),
                        "original group/material map association",
                    )?;
                    bindings.push((slot, name));
                } else {
                    missing = true;
                    break;
                }
            }
            if missing {
                excluded.push(Exclusion {
                    instance: s.instance,
                    source: s.source.clone(),
                    part: part.into(),
                    reason: "missing material map".into(),
                });
                continue;
            }
            pending.push((s.clone(), gi, bindings));
        }
        drop(models);
        plan.check(&ticket)?;
        let mut names = BTreeSet::new();
        for (_, _, bindings) in &pending {
            for (_, name) in bindings {
                names.insert(name.clone());
            }
        }
        let mut total = 0u64;
        for name in &names {
            let s = self
                .inner
                .original
                .textures
                .get(name)
                .ok_or(Error::Invalid("missing original texture snapshot"))?;
            total = total
                .checked_add(reported_mip_bytes(s.bytes())?)
                .ok_or(Error::Staging)?;
        }
        let _permit = self
            .inner
            .scratch
            .acquire(total.checked_mul(2).ok_or(Error::Staging)?)?;
        plan.check(&ticket)?;
        let mut decoded = BTreeMap::new();
        for name in &names {
            plan.check(&ticket)?;
            let source = &self.inner.original.textures[name];
            let t = texture::read_texture(source.bytes())?;
            decoded.insert(name.clone(), t);
        }
        let mut accepted = Vec::new();
        let mut used = BTreeSet::new();
        for (s, gi, bindings) in pending {
            let mut reason = None;
            for (slot, name) in &bindings {
                let t = &decoded[name];
                if !self.inner.profile.formats().contains(&t.source_format) {
                    reason = Some("unsupported texture format");
                    break;
                }
                if self.inner.profile == Profile::Standard
                    && *slot == 12
                    && !t.mips.iter().all(|m| opaque_bc3(&m.bytes))
                {
                    reason = Some("nonopaque ORM requires native CB4 inputs");
                    break;
                }
            }
            if let Some(reason) = reason {
                excluded.push(Exclusion {
                    instance: s.instance,
                    source: s.source.clone(),
                    part: text(&s.part, "name")?.into(),
                    reason: reason.into(),
                });
            } else {
                for (_, name) in &bindings {
                    used.insert(name.clone());
                }
                accepted.push((s, gi, bindings));
            }
        }
        let mut images = BTreeMap::new();
        let mut specs = BTreeMap::new();
        for name in &used {
            let t = &decoded[name];
            let declaration = declaration(t)?;
            let spec = AssetSpec::from_declaration(&declaration)?;
            let id = spec.id();
            specs.entry(id).or_insert(spec);
            let mut at = 0;
            let ranges = t
                .mips
                .iter()
                .map(|m| {
                    let r = at..at + m.bytes.len();
                    at = r.end;
                    r
                })
                .collect();
            images.insert(
                name.clone(),
                Arc::new(Image {
                    id,
                    declaration,
                    ranges,
                    source_sha: self.inner.original.textures[name].sha256(),
                }),
            );
        }
        plan.check(&ticket)?;
        let reservation = self
            .inner
            .store
            .reserve(&specs.values().cloned().collect::<Vec<_>>())?;
        let mut snapshots = BTreeMap::new();
        for name in &used {
            plan.check(&ticket)?;
            let image = &images[name];
            if snapshots.contains_key(&image.id) {
                continue;
            }
            let spec = &specs[&image.id];
            let snapshot = if let Some(cached) = reservation.cached(image.id)? {
                cached
            } else {
                let n =
                    usize::try_from(spec.bytes()).map_err(|_| Error::Invalid("payload size"))?;
                let mut bytes = Arc::<[u8]>::new_uninit_slice(n);
                let target = Arc::get_mut(&mut bytes).unwrap();
                let mut at = 0;
                for mip in &decoded[name].mips {
                    for v in mip.bytes.iter() {
                        target[at].write(*v);
                        at += 1
                    }
                }
                need(at == n, "complete texture initialization")?;
                // SAFETY: exact n bytes initialized above, count verified before assume_init.
                let bytes = unsafe { bytes.assume_init() };
                let a = AssetBytes::new(name.as_str(), bytes);
                Snapshot::admit(&a, spec.bytes(), spec.payload_sha256())?
            };
            snapshots.insert(image.id, snapshot);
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
        let mut draws = Vec::new();
        for (s, gi, bindings) in accepted {
            draws.push(BankDraw {
                instance: s.instance,
                entity: s.entity,
                source: s.source,
                part: text(&s.part, "name")?.into(),
                world: s.world,
                normal: s.normal,
                determinant_sign: s.sign,
                lineage: s.lineage,
                geometry: GeometryView {
                    data: geometries[&gi].clone(),
                    life: life.clone(),
                },
                materials: bindings
                    .into_iter()
                    .map(|(slot, logical_name)| MaterialBinding {
                        slot,
                        image: ImageView {
                            data: images[&logical_name].clone(),
                            life: life.clone(),
                        },
                        logical_name,
                    })
                    .collect(),
            });
        }
        excluded.sort_by_key(|s| {
            life.plan.inner.order[&(s.instance, s.source.clone(), s.part.clone())]
        });
        life.check()?;
        Ok(BankProduct {
            life,
            draws,
            excluded,
        })
    }
}
#[cfg(test)]
fn validate_raw(raw: &RawVertexStream) -> Result<()> {
    validate_profile_raw(raw, Profile::Standard)
}
fn validate_profile_raw(raw: &RawVertexStream, profile: Profile) -> Result<()> {
    let fields = raw.fields();
    let bank = [
        ("Position", 17, 4, 0, 8),
        ("Normal", 13, 4, 8, 4),
        ("Tangent", 13, 4, 12, 4),
        ("TextureCoordinates0", 21, 2, 16, 4),
    ];
    let foliage = [
        ("Position", 17, 4, 0, 8),
        ("Normal", 13, 4, 8, 4),
        ("Tangent", 13, 4, 12, 4),
        ("DiffuseColor0", 14, 4, 16, 4),
        ("TextureCoordinates0", 21, 2, 20, 4),
    ];
    let expected = if profile == Profile::Standard {
        bank.as_slice()
    } else {
        foliage.as_slice()
    };
    need(
        raw.stride() == profile.stride()
            && fields.len() == expected.len()
            && fields
                .iter()
                .zip(expected)
                .all(|(f, &(name, kind, count, offset, bytes))| {
                    f.name == name
                        && f.original_kind == kind
                        && f.array_len == count
                        && f.offset == offset
                        && f.byte_size == bytes
                }),
        "exact source material vertex declaration",
    )
}
pub(crate) fn reported_mip_bytes(b: &[u8]) -> Result<u64> {
    need(b.len() >= 44, "texture header")?;
    let levels = u32::from_le_bytes(b[28..32].try_into().unwrap()) as usize;
    need(
        levels > 0 && levels <= 16 && 36 + 8 * levels <= b.len(),
        "texture mip table",
    )?;
    let mut total = 0u64;
    for i in 0..levels {
        total = total
            .checked_add(u32::from_le_bytes(b[36 + 8 * i..40 + 8 * i].try_into().unwrap()) as u64)
            .ok_or(Error::Staging)?;
    }
    need(total <= 128 * 1024 * 1024, "decoded texture bound")?;
    Ok(total)
}
fn opaque_bc3(b: &[u8]) -> bool {
    if b.len() % 16 != 0 {
        return false;
    }
    for block in b.chunks_exact(16) {
        let a = block[0] as u32;
        let c = block[1] as u32;
        let mut bits = 0u64;
        for (i, b) in block[2..8].iter().enumerate() {
            bits |= (*b as u64) << (8 * i)
        }
        for _ in 0..16 {
            let i = (bits & 7) as u32;
            bits >>= 3;
            let opaque = match i {
                0 => a == 255,
                1 => c == 255,
                _ if a > c => (8 - i) * a + (i - 1) * c == 7 * 255,
                6 => false,
                7 => true,
                _ => (6 - i) * a + (i - 1) * c == 5 * 255,
            };
            if !opaque {
                return false;
            }
        }
    }
    true
}
pub(crate) fn declaration(t: &texture::Texture) -> Result<Value> {
    let format = match t.source_format {
        61 => 77,
        62 => 78,
        63 => 80,
        _ => return Err(Error::Invalid("accepted BC3 format")),
    };
    let mut h = Sha256::new();
    for m in &t.mips {
        h.update(&m.bytes)
    }
    let payload = hex(h.finalize());
    let lengths: Vec<_> = t.mips.iter().map(|m| m.bytes.len() as u64).collect();
    let shape = json!({"kind":2,"width":t.width,"height":t.height,"layers":1,"mips":t.mips.len(),"format":format,"resourceDimension":"texture2d","sampleCount":1,"sampleQuality":0,"resourceFlags":0,"viewDimension":"texture2d","componentMapping":"D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING","mostDetailedMip":0,"firstArraySlice":0,"arraySize":1,"planeSlice":0,"minLODClamp":0});
    let identity = json!({"shape":shape,"lengths":lengths,"payloadSHA256":payload});
    let mut h = Sha256::new();
    h.update(b"d2rvs/texture-asset49/v1\0");
    h.update(serde_json::to_vec(&identity).unwrap());
    let id = hex(h.finalize());
    Ok(
        json!({"id":id,"path":format!("assets/{}/{}.bin",&id[..2],id),"shape":shape,"lengths":lengths,"payloadSHA256":payload,"bytes":lengths.iter().sum::<u64>()}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        authority::{Authority, Domain},
        terrain::CatalogInput,
    };
    fn snapshot(v: Value) -> Snapshot {
        let a = AssetBytes::new("authored-bank-test", serde_json::to_vec(&v).unwrap());
        Snapshot::admit(&a, a.bytes().len() as u64, a.sha256()).unwrap()
    }
    fn scene() -> SceneInput {
        SceneInput {
            assembly: snapshot(
                json!({"placements":[{"resolvedModel":"data/model","model":{"visibleLayers":1},"transformChain":[{"entity":"test","transform":null}],"offsetWorld":[0,0,0],"placement":{"kind":"preset"}}],"roomGround":[]}),
            ),
            anchor: snapshot(json!({"anchor":[3,0,3]})),
            catalogs: vec![CatalogInput {
                assets: snapshot(
                    json!({"parts":[{"source":"data/model","name":"part","renderLayer":1}]}),
                ),
                mesh: snapshot(json!(null)),
                materials: snapshot(
                    json!({"records":[{"source":"data/model","materials":[{"mesh":"part","technique":"StandardMaterial"}]}]}),
                ),
            }],
        }
    }
    fn open(input: SceneInput) -> (Authority, BankProducer) {
        let d = Domain::new();
        let a = Authority::from_snapshots(
            d.clone(),
            input.assembly.sha256(),
            vec![input.assembly.clone()],
        )
        .unwrap();
        let p = BankProducer::new(
            a.source(),
            SnapshotStore::new(d).unwrap(),
            StagingBudget::new(MAX_STAGING_BYTES).unwrap(),
            input,
            OriginalInputs {
                models: BTreeMap::new(),
                textures: BTreeMap::new(),
            },
        )
        .unwrap();
        (a, p)
    }
    #[test]
    fn null_transform_anchor_once_and_null_technique_excluded() {
        let (a, p) = open(scene());
        let plan = p.plan(0, 0).unwrap();
        assert_eq!(plan.inner.selected[0].world[3], [3., 0., 3., 1.]);
        let mut s = scene();
        let mut v = encoded::parse_json(s.catalogs[0].materials.bytes()).unwrap();
        v["records"][0]["materials"][0]["technique"] = Value::Null;
        s.catalogs[0].materials = snapshot(v);
        let (_a, p) = open(s);
        let plan = p.plan(0, 0).unwrap();
        assert!(plan.inner.selected.is_empty());
        assert_eq!(plan.inner.excluded.len(), 1);
        a.close();
    }
    #[test]
    fn finite_inputs_anchor_addition_overflow_rejected() {
        for axis in 0..3 {
            let mut s = scene();
            let mut a = encoded::parse_json(s.assembly.bytes()).unwrap();
            let mut position = json!({"x":0.,"y":0.,"z":0.});
            position[["x", "y", "z"][axis]] = json!(f64::MAX);
            a["placements"][0]["transformChain"][0]["transform"] = json!({
                "position":position,"orientation":{"x":0.,"y":0.,"z":0.,"w":1.},
                "scale":{"x":1.,"y":1.,"z":1.},"inheritOnlyPosition":false
            });
            s.assembly = snapshot(a);
            let mut anchor = [0.; 3];
            anchor[axis] = f64::MAX;
            s.anchor = snapshot(json!({"anchor":anchor}));
            let (_a, p) = open(s);
            assert!(matches!(
                p.plan(0, 0),
                Err(Error::Invalid("finite composed world"))
            ));
            assert_eq!(p.inner.source.domain().stats().unwrap().bytes, 0);
            assert_eq!(p.inner.scratch.used(), 0);
        }
    }
    #[test]
    fn finite_inputs_chain_addition_overflow_rejected() {
        let mut s = scene();
        let mut a = encoded::parse_json(s.assembly.bytes()).unwrap();
        let transform = json!({"position":{"x":f64::MAX,"y":0.,"z":0.},
            "orientation":{"x":0.,"y":0.,"z":0.,"w":1.},
            "scale":{"x":1.,"y":1.,"z":1.},"inheritOnlyPosition":false});
        a["placements"][0]["transformChain"] = json!([
            {"entity":"parent","transform":transform},
            {"entity":"child","transform":transform}]);
        s.assembly = snapshot(a);
        let (_a, p) = open(s);
        assert!(matches!(
            p.plan(0, 0),
            Err(Error::Invalid("finite composed world"))
        ));
    }
    #[test]
    fn healthy_composed_translation_preserved_exactly() {
        let mut s = scene();
        let mut a = encoded::parse_json(s.assembly.bytes()).unwrap();
        a["placements"][0]["transformChain"][0]["transform"] = json!({
            "position":{"x":10.,"y":-2.,"z":7.},
            "orientation":{"x":0.,"y":0.,"z":0.,"w":1.},
            "scale":{"x":1.,"y":1.,"z":1.},"inheritOnlyPosition":false});
        a["placements"][0]["offsetWorld"] = json!([4., 6., 8.]);
        s.assembly = snapshot(a);
        s.anchor = snapshot(json!({"anchor":[3.,5.,-9.]}));
        let (_a, p) = open(s);
        let plan = p.plan(0, 0).unwrap();
        assert_eq!(plan.inner.selected[0].world[3], [17., 9., 6., 1.]);
        assert!(
            plan.inner.selected[0]
                .world
                .iter()
                .flatten()
                .all(|v| v.is_finite())
        );
    }
    #[test]
    fn missing_required_fields_do_not_become_null() {
        for key in ["transform", "kind", "technique"] {
            let mut s = scene();
            if key == "technique" {
                let mut v = encoded::parse_json(s.catalogs[0].materials.bytes()).unwrap();
                v["records"][0]["materials"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove(key);
                s.catalogs[0].materials = snapshot(v);
            } else {
                let mut v = encoded::parse_json(s.assembly.bytes()).unwrap();
                let dst = if key == "kind" {
                    &mut v["placements"][0]["placement"]
                } else {
                    &mut v["placements"][0]["transformChain"][0]
                };
                dst.as_object_mut().unwrap().remove(key);
                s.assembly = snapshot(v);
            }
            let (_a, p) = open(s);
            assert!(p.plan(0, 0).is_err(), "{key}");
        }
    }
    #[test]
    fn malformed_kind_technique_and_transform_fail() {
        for key in ["transform", "kind", "technique"] {
            let mut s = scene();
            if key == "technique" {
                let mut v = encoded::parse_json(s.catalogs[0].materials.bytes()).unwrap();
                v["records"][0]["materials"][0][key] = json!(42);
                s.catalogs[0].materials = snapshot(v);
            } else {
                let mut v = encoded::parse_json(s.assembly.bytes()).unwrap();
                if key == "kind" {
                    v["placements"][0]["placement"][key] = json!(42)
                } else {
                    v["placements"][0]["transformChain"][0][key] = json!(42)
                }
                s.assembly = snapshot(v);
            }
            let (_a, p) = open(s);
            assert!(p.plan(0, 0).is_err());
        }
    }
    #[test]
    fn first_source_part_and_material_precedence() {
        let mut s = scene();
        let mut other = s.catalogs[0].clone();
        other.materials = snapshot(
            json!({"records":[{"source":"data/model","materials":[{"mesh":"part","technique":null}]}]}),
        );
        s.catalogs.push(other);
        let (_a, p) = open(s);
        assert_eq!(p.plan(0, 0).unwrap().inner.selected.len(), 1);
    }
    #[test]
    fn owner_window_and_visibility_are_explicit() {
        let mut s = scene();
        let mut v = encoded::parse_json(s.assembly.bytes()).unwrap();
        v["placements"][0]["offsetWorld"] = json!([160, 0, 0]);
        s.assembly = snapshot(v.clone());
        let (_a, p) = open(s.clone());
        assert!(p.plan(0, 0).unwrap().inner.selected.is_empty());
        assert_eq!(p.plan(16, 0).unwrap().inner.selected.len(), 1);
        v["placements"][0]["model"]["visibleLayers"] = json!(0);
        s.assembly = snapshot(v);
        let (_a, p) = open(s);
        assert!(p.plan(16, 0).unwrap().inner.selected.is_empty());
        assert!(p.plan(-16, 0).is_err());
        assert!(p.plan(17, 0).is_err());
    }
    #[test]
    fn exact_epoch_and_demand_before_decoder() {
        let (a, p) = open(scene());
        let plan = p.plan(0, 0).unwrap();
        let demand = BTreeMap::from([(plan.key().to_owned(), plan.content())]);
        a.publish(1, demand.clone()).unwrap();
        let b = Authority::from_snapshots(
            a.source().domain(),
            a.source().identity(),
            vec![p.inner.input.assembly.clone()],
        )
        .unwrap();
        b.publish(1, demand).unwrap();
        assert!(matches!(
            p.prepare(plan.clone(), b.ticket(plan.key()).unwrap()),
            Err(Error::Authority(_))
        ));
        let ticket = a.ticket(plan.key()).unwrap();
        a.publish(2, BTreeMap::new()).unwrap();
        assert!(matches!(p.prepare(plan, ticket), Err(Error::Authority(_))));
    }
    #[test]
    fn source_close_and_foreign_store_reject() {
        let (a, p) = open(scene());
        let s = scene();
        assert!(
            BankProducer::new(
                a.source(),
                SnapshotStore::new(Domain::new()).unwrap(),
                p.inner.scratch.clone(),
                s,
                p.inner.original.clone()
            )
            .is_err()
        );
        a.close();
        assert!(p.plan(0, 0).is_err());
    }
    #[test]
    fn scratch_shared_concurrency_overflow_and_release() {
        let b = StagingBudget::new(100).unwrap();
        let p = b.acquire(60).unwrap();
        let c = b.clone();
        std::thread::spawn(move || {
            assert!(c.acquire(41).is_err());
            let q = c.acquire(40).unwrap();
            assert_eq!(c.used(), 100);
            drop(q);
        })
        .join()
        .unwrap();
        assert_eq!(b.used(), 60);
        assert!(b.acquire(u64::MAX).is_err());
        drop(p);
        assert_eq!(b.used(), 0);
        assert_eq!(b.peak(), 100);
        assert!(StagingBudget::new(MAX_STAGING_BYTES + 1).is_err());
    }
    #[test]
    fn exact_raw20_not_foliage_or_renamed_field() {
        let fs: Vec<_> = [
            ("Position", 17, 4, 0, 8),
            ("Normal", 13, 4, 8, 4),
            ("Tangent", 13, 4, 12, 4),
            ("TextureCoordinates0", 21, 2, 16, 4),
        ]
        .into_iter()
        .map(|(n, k, a, o, b)| d2r_assets::model::RawVertexField {
            name: n.into(),
            original_kind: k,
            array_len: a,
            offset: o,
            byte_size: b,
        })
        .collect();
        let r = RawVertexStream::new(Arc::from([0u8; 20]), 1, 20, fs.clone()).unwrap();
        assert!(validate_raw(&r).is_ok());
        let mut bad = fs.clone();
        bad[0].original_kind = 15;
        let r = RawVertexStream::new(Arc::from([0u8; 20]), 1, 20, bad).unwrap();
        assert!(validate_raw(&r).is_err());
        let mut bad = fs;
        bad[3].name = "guessedUV".into();
        let r = RawVertexStream::new(Arc::from([0u8; 20]), 1, 20, bad).unwrap();
        assert!(validate_raw(&r).is_err());
    }
    #[test]
    fn bc3_alpha_all_endpoints_and_indices_exact() {
        for a in [0u8, 1, 128, 254, 255] {
            for b in [0u8, 1, 128, 254, 255] {
                for i in 0..8 {
                    let mut block = [0u8; 16];
                    block[0] = a;
                    block[1] = b;
                    let mut bits = 0u64;
                    for p in 0..16 {
                        bits |= (i as u64) << (3 * p);
                    }
                    block[2..8].copy_from_slice(&bits.to_le_bytes()[..6]);
                    let alpha = match i {
                        0 => a as f64,
                        1 => b as f64,
                        _ if a > b => ((8 - i) as f64 * a as f64 + (i - 1) as f64 * b as f64) / 7.,
                        6 => 0.,
                        7 => 255.,
                        _ => ((6 - i) as f64 * a as f64 + (i - 1) as f64 * b as f64) / 5.,
                    };
                    assert_eq!(opaque_bc3(&block), alpha == 255.);
                }
            }
        }
        assert!(!opaque_bc3(&[0; 15]));
    }
    #[test]
    fn foliage_profile_exact_layout_and_not_bank() {
        let fields: Vec<_> = [
            ("Position", 17, 4, 0, 8),
            ("Normal", 13, 4, 8, 4),
            ("Tangent", 13, 4, 12, 4),
            ("DiffuseColor0", 14, 4, 16, 4),
            ("TextureCoordinates0", 21, 2, 20, 4),
        ]
        .into_iter()
        .map(
            |(name, original_kind, array_len, offset, byte_size)| model::RawVertexField {
                name: name.into(),
                original_kind,
                array_len,
                offset,
                byte_size,
            },
        )
        .collect();
        let raw = RawVertexStream::new(Arc::from([0u8; 24]), 1, 24, fields.clone()).unwrap();
        assert!(validate_profile_raw(&raw, Profile::Foliage).is_ok());
        assert!(validate_profile_raw(&raw, Profile::Standard).is_err());
        let mut wrong = fields;
        wrong[3].original_kind = 12;
        let raw = RawVertexStream::new(Arc::from([0u8; 24]), 1, 24, wrong).unwrap();
        assert!(validate_profile_raw(&raw, Profile::Foliage).is_err());
        assert_eq!(
            Profile::Foliage.maps(),
            &[
                (10, "AlbedoTexture"),
                (11, "NormalTexture"),
                (12, "ORMTexture"),
                (13, "BackscatterTexture")
            ]
        );
        assert_eq!(Profile::Foliage.formats(), &[61, 62, 63]);
        assert!(!Profile::Standard.formats().contains(&63));
    }
    #[test]
    fn foliage_source_lineage_exact_declared_biomes_and_profile_identity() {
        let mut input = scene();
        let mut a = encoded::parse_json(input.assembly.bytes()).unwrap();
        a["placements"][0]["transformChain"][0]["source"] = json!("data/preset.json");
        a["placements"][0]["transformChain"][0]["id"] = json!(15);
        a["placements"][0]["model"]["lightMask"] = json!(19);
        a["biomes"] = json!([{"source":"data/other.json","biomeFilename":"data/unknown.json"},{"source":"data/preset.json","biomeFilename":"data/actual.json"},{"source":"data/preset.json","biomeFilename":"data/second.json"}]);
        input.assembly = snapshot(a);
        let mut m = encoded::parse_json(input.catalogs[0].materials.bytes()).unwrap();
        m["records"][0]["materials"][0]["technique"] = json!("FoliageMaterial");
        input.catalogs[0].materials = snapshot(m);
        let d = Domain::new();
        let a = Authority::from_snapshots(
            d.clone(),
            input.assembly.sha256(),
            vec![input.assembly.clone()],
        )
        .unwrap();
        let store = SnapshotStore::new(d).unwrap();
        let scratch = StagingBudget::new(MAX_STAGING_BYTES).unwrap();
        let original = OriginalInputs {
            models: BTreeMap::new(),
            textures: BTreeMap::new(),
        };
        let f = BankProducer::with_profile(
            a.source(),
            store.clone(),
            scratch.clone(),
            input.clone(),
            original.clone(),
            Profile::Foliage,
            &[[7; 32], [8; 32]],
        )
        .unwrap();
        let standard =
            BankProducer::new(a.source(), store, scratch, input.clone(), original).unwrap();
        let fp = f.plan(0, 0).unwrap();
        let sp = standard.plan(0, 0).unwrap();
        assert_ne!(fp.content(), sp.content());
        assert_eq!(fp.key(), "foliage/0-0");
        assert_eq!(sp.key(), "bank/0-0");
        assert!(sp.inner.selected.is_empty());
        let lineage = fp.inner.selected[0].lineage.as_ref().unwrap();
        assert_eq!(lineage.assembly_sha256, input.assembly.sha256());
        assert_eq!(lineage.model["lightMask"], 19);
        assert_eq!(lineage.transform_chain[0]["id"], 15);
        assert_eq!(
            lineage
                .declared_biomes
                .iter()
                .map(|v| v.assembly_index)
                .collect::<Vec<_>>(),
            [1, 2]
        );
        a.publish(1, BTreeMap::from([(fp.key().into(), fp.content())]))
            .unwrap();
        let ticket = a.ticket(fp.key()).unwrap();
        assert!(matches!(
            standard.prepare(fp, ticket),
            Err(Error::Invalid("foreign bank plan"))
        ));
    }
    #[test]
    fn foliage_missing_biome_and_chain_source_fail_closed() {
        let (a, p) = open(scene());
        let f = BankProducer::with_profile(
            a.source(),
            p.inner.store.clone(),
            p.inner.scratch.clone(),
            p.inner.input.clone(),
            p.inner.original.clone(),
            Profile::Foliage,
            &[],
        )
        .unwrap();
        assert!(f.plan(0, 0).is_err());
        a.close();
        let mut input = scene();
        let mut assembly = encoded::parse_json(input.assembly.bytes()).unwrap();
        assembly["biomes"] = json!([]);
        input.assembly = snapshot(assembly);
        let mut material = encoded::parse_json(input.catalogs[0].materials.bytes()).unwrap();
        material["records"][0]["materials"][0]["technique"] = json!("FoliageMaterial");
        input.catalogs[0].materials = snapshot(material);
        let (a, p) = open(input);
        let f = BankProducer::with_profile(
            a.source(),
            p.inner.store.clone(),
            p.inner.scratch.clone(),
            p.inner.input.clone(),
            p.inner.original.clone(),
            Profile::Foliage,
            &[],
        )
        .unwrap();
        assert!(f.plan(0, 0).is_err());
    }
    #[test]
    fn mip_staging_header_bounds() {
        assert!(reported_mip_bytes(&[]).is_err());
        let mut b = vec![0u8; 44];
        b[28..32].copy_from_slice(&1u32.to_le_bytes());
        b[36..40].copy_from_slice(&16u32.to_le_bytes());
        assert_eq!(reported_mip_bytes(&b).unwrap(), 16);
        b[36..40].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(reported_mip_bytes(&b).is_err());
        b[28..32].copy_from_slice(&17u32.to_le_bytes());
        assert!(reported_mip_bytes(&b).is_err());
    }
}
