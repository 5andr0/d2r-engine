//! ExactCaseAliases/anchor27 controlled riverbank source products.
//! Original entity/model/biome declarations are distinct from authored selection,
//! offset/anchor/crop policy. No shader, full banks, current frame or ReadyWindow.
use crate::{
    authority::{SnapshotStore, SourceCapability, Ticket, parse_sha},
    bank::{
        self, BankPlan, BankProducer, BankProduct, Error, OriginalInputs, Profile, Result,
        StagingBudget,
    },
    bank_geometry::BankGeometryStore,
    bank_scene::{JoinSources, original_chain_join},
    encoded,
    foliage::{FoliagePlan, FoliageProducer, FoliageProduct, ShaderInputs},
    snapshot::Snapshot,
    terrain::{CatalogInput, SceneInput, TerrainScene},
};
use d2r_assets::source::AssetBytes;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, sync::Arc};
pub const PROFILE: &str = "selection29-anchor27-controlled-riverbank37/v1";
pub const SELECTION_SHA: &str = "a472ebdee28d6a5fbd8e86afe8938782f97fb7a5ac78c97a8bac1f72767dd855";
pub const ANCHOR_SHA: &str = "7eb222db33eba30619a375498ee38e5fc908e39f5cd05d32b4bd1e7c1cd852f5";
pub const WINDOWS: [[i32; 2]; 4] = [[32, 16], [48, 16], [32, 32], [48, 32]];
const DOCUMENTS: &[(&str, &str)] = &[
    (
        "data/hd/env/cluster/act1/outdoors/object/object_13.json",
        "ce5b414d2c8f09abca9dab4b047bf841facdb0a8d2d65e6d86fa538cc19581ef",
    ),
    (
        "data/hd/env/cluster/act1/outdoors/pud/pud_0.json",
        "b49f712f32715616f80aacf15d25513f8ec248d070f2094b749c6361471c5eb1",
    ),
    (
        "data/hd/env/cluster/act1/outdoors/pud/pud_1.json",
        "4e94a31a4f78332570c990de5a6c73122ee036c90cb6c3fe4bcb4f8a15508853",
    ),
    (
        "data/hd/env/cluster/act1/outdoors/pud/pud_2.json",
        "9d9fa653d6a9a61255c225ca1f13a0af230b95a7ae70d3b87968f48eb909605f",
    ),
    (
        "data/hd/env/cluster/act1/outdoors/pud/pud_3.json",
        "c8a9a2caa7e0f08aa1b1d3aab8d05e4be56b768b4cdfebe8d26440d71460cd82",
    ),
    (
        "data/hd/env/cluster/act1/outdoors/shrined/shrined_0.json",
        "5a78de2ffe774b32b94938a1693efa474e0a933cd61d68283c98d46c8f2b8493",
    ),
    (
        "data/hd/env/cluster/act1/outdoors/shrineh/shrineh_0.json",
        "67cafb0380c589e7c877b76b07436eb2f0006bf272bcc764c9d5e6c90b5a34da",
    ),
    (
        "data/hd/env/cluster/act1/outdoors/stone/stone_13.json",
        "d98aefd93828748725ef8d97782b7bc16088a48b3a0ca3ff89559bbe8746c637",
    ),
    (
        "data/hd/env/cluster/act1/outdoors/stone/stone_19.json",
        "3881fea15c48c8357bdf2f81e1c3696c1cdfeef3d4d74276e793ac69c54041e0",
    ),
    (
        "data/hd/env/cluster/act1/outdoors/stone/stone_20.json",
        "1e73503c76632f24c4e818d23ce44aa1b182a0b9e283d49fa0385d89ca81966c",
    ),
    (
        "data/hd/env/cluster/act1/outdoors/stone/stone_8.json",
        "05058e17962b294764146a817639b406c4fed4fa2b17f89018bccff3e97517d5",
    ),
    (
        "data/hd/env/cluster/act1/outdoors/swamp/swamp_12.json",
        "4944257cb6538e93e4893b80bbfb12c4857a374245fad1fa0e321dacf59090e1",
    ),
    (
        "data/hd/env/cluster/act1/outdoors/swamp/swamp_22.json",
        "9f7314e3b6d6aa94384765d696112150b5319514a20c4afd5adbedbaf7d2202f",
    ),
    (
        "data/hd/env/cluster/act1/outdoors/trees/trees_5.json",
        "4ca48324e04424cdd73e10a67dfd0fd1a5226caa971fc55a840a2017de21ca34",
    ),
    (
        "data/hd/env/cluster/act1/outdoors/trees/trees_9.json",
        "425c193a891c72122a1a6157fcd67c2bd7befc49b62f71c862b6ddf987a74423",
    ),
    (
        "data/hd/env/model/global/prop/act1/outdoors/prefab/stone_clusters/pf_stone19.json",
        "e4530b66b380d3c7e8a587b385cabc94e252699029acd546df6ec7cc299d3d25",
    ),
    (
        "data/hd/env/preset/act1/outdoors/lriverc.json",
        "848cbb86ce4e636b62e3eedd7ab5d81e0ac1ee8a59c25cbdcd1fbf0dd0621e05",
    ),
    (
        "data/hd/env/preset/act1/outdoors/uriver.json",
        "d66840844e7ab98c7991898c202dd85eaa5754c795ac58efd5669df3a88f4202",
    ),
];
const CATALOGS: [[&str; 3]; 5] = [
    [
        "3c07a0708840a61b5520f20461f4cc35d3934eec22117aa7d93aa6ee4e0c838d",
        "ccc41673aea3aad1b2aab1c3c90c26fd117631052281476240952a0f59de6cff",
        "d4f2d530fabf36a7905f9a3223c43742db5078bf32545efe732bfa67acdac62f",
    ],
    [
        "df3105a2e3c748caf8635133f2c783a9a4d444e28b3b9e5953f1362834f93327",
        "0e310edfc81687febf6578ac036ed6c213a09c46fee534c67ea7881d8ce47bc3",
        "2d947cfb61a1bb7149604ec8f706216e8a47ce2ced9938f18dfdd0a3c274ac33",
    ],
    [
        "c84188bf3fc71862824c8697c78fd901d2699dac68d1f5408bfd491dcbf70a49",
        "1b2ab11e74b74af60fb23bd5c94facab1eac20c47958a4e83a81cc1e3b5bb15f",
        "9177ad2a23a161c3c4ece6184eef6353d7dd8c6300afbfb5cd03af7217f3d3c4",
    ],
    [
        "eb8c910e5a8bd4625facb8d864cc49359f6d2ad5f3ffbe43777bfae3da246dbc",
        "50afd01dc2824b975717d276032229fe69835a47649ecc89324413f933baf094",
        "cba5dfb596a3a9992b2292e938015934879284d7b7716f811c053e506017299d",
    ],
    [
        "97e47bbcbae5443ef6582a5465afb71b5129b49d8a15c24e4fb2d99dcca18f3a",
        "7fd4622b43b8d25bbc08cd7fe8743d0f216b5439c236a598f6dd51992f1317e2",
        "6e5fceeb0b7ba5b9f91eabbfcdc024163d4882eb54227a05c5f5a04972072798",
    ],
];

fn need(v: bool, message: &'static str) -> Result<()> {
    if v {
        Ok(())
    } else {
        Err(Error::Invalid(message))
    }
}
fn field<'a>(v: &'a Value, key: &str) -> Result<&'a Value> {
    v.get(key).ok_or(Error::Invalid("riverbank required field"))
}
fn text<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    field(v, key)?
        .as_str()
        .ok_or(Error::Invalid("riverbank string"))
}
fn array<'a>(v: &'a Value, key: &str) -> Result<&'a Vec<Value>> {
    field(v, key)?
        .as_array()
        .ok_or(Error::Invalid("riverbank array"))
}
fn vector(v: &Value) -> Result<[f64; 3]> {
    let a = v.as_array().ok_or(Error::Invalid("riverbank vector"))?;
    need(a.len() == 3, "riverbank vector length")?;
    let mut out = [0.; 3];
    for (o, x) in out.iter_mut().zip(a) {
        *o = x
            .as_f64()
            .filter(|n| n.is_finite())
            .ok_or(Error::Invalid("riverbank finite offset"))?;
    }
    Ok(out)
}
fn sha(s: &Snapshot, expected: &str) -> Result<()> {
    need(
        s.sha256() == parse_sha(expected)?,
        "exact retained riverbank source",
    )
}
fn snapshot(value: &Value) -> Result<Snapshot> {
    let bytes = serde_json::to_vec(value)
        .map_err(|_| Error::Invalid("riverbank metadata serialization"))?;
    let a = AssetBytes::new(PROFILE, bytes);
    Ok(Snapshot::admit(&a, a.bytes().len() as u64, a.sha256())?)
}
fn digest(value: &Value) -> Result<[u8; 32]> {
    Ok(
        Sha256::digest(
            serde_json::to_vec(value).map_err(|_| Error::Invalid("riverbank identity"))?,
        )
        .into(),
    )
}
/// Descriptive source provenance, never a current draw permit.
#[derive(Clone)]
pub struct Placement {
    identity: [u8; 32],
    row: u32,
    original: Value,
    nodes: Value,
    model_sha: [u8; 32],
    owner: [i32; 2],
}
impl Placement {
    pub fn identity(&self) -> [u8; 32] {
        self.identity
    }
    pub fn selection_row(&self) -> u32 {
        self.row
    }
    pub fn original_record(&self) -> &Value {
        &self.original
    }
    pub fn original_nodes(&self) -> &Value {
        &self.nodes
    }
    pub fn original_model_sha256(&self) -> [u8; 32] {
        self.model_sha
    }
    pub fn window(&self) -> [i32; 2] {
        self.owner
    }
}
struct Cohort {
    input: SceneInput,
    selection: Snapshot,
    placements: Vec<Placement>,
    biomes: Value,
    _sources: JoinSources,
}
/// Sealed exact profile. Original files are immutable snapshots; derived metadata
/// is outside the typed texture/geometry budget and shared once per cohort.
#[derive(Clone)]
pub struct RiverbankInputs {
    inner: Arc<Cohort>,
}
impl RiverbankInputs {
    pub fn load(
        selection: Snapshot,
        anchor: Snapshot,
        mut catalogs: Vec<CatalogInput>,
        lod_table: Snapshot,
        documents: BTreeMap<String, Snapshot>,
    ) -> Result<Self> {
        sha(&selection, SELECTION_SHA)?;
        sha(&anchor, ANCHOR_SHA)?;
        need(
            catalogs.len() == CATALOGS.len(),
            "ordered riverbank catalogs",
        )?;
        need(
            documents.len() == DOCUMENTS.len(),
            "complete original riverbank documents",
        )?;
        let mut sources = serde_json::Map::new();
        let mut biomes = Vec::new();
        for (name, expected) in DOCUMENTS {
            let s = documents
                .get(*name)
                .ok_or(Error::Invalid("missing original riverbank document"))?;
            sha(s, expected)?;
            sources.insert((*name).into(), json!({"sha256":expected}));
            let doc = encoded::parse_json(s.bytes())?;
            // Preserve field presence, type and raw value. These are declarations, not
            // generated membership or quality/scatter settings.
            let mut fields = serde_json::Map::new();
            for key in ["biomeFilename", "perTileBiomeOverrides", "terrain"] {
                if let Some(v) = doc.get(key) {
                    fields.insert(key.into(), v.clone());
                }
            }
            biomes.push(json!({"source":name,"sourceSha256":expected,"declaredFields":fields}));
        }
        let mut models = BTreeMap::new();
        let mut audits = BTreeMap::new();
        for (c, expected) in catalogs.iter().zip(CATALOGS) {
            sha(&c.assets, expected[0])?;
            sha(&c.mesh, expected[1])?;
            sha(&c.materials, expected[2])?;
            let a = encoded::parse_json(c.assets.bytes())?;
            for s in array(&a, "sources")? {
                let name = text(s, "path")?.to_ascii_lowercase();
                let hash = parse_sha(text(s, "sha256")?)?;
                if let Some(old) = models.insert(name, hash) {
                    need(old == hash, "conflicting original model catalogs")?;
                }
            }
            let m = encoded::parse_json(c.materials.bytes())?;
            for row in array(&m, "records")? {
                audits.insert(text(row, "source")?.to_owned(), row.clone());
            }
        }
        // scene_anchor27 rmap.update is LAST audit wins; geometry remains FIRST part.
        let merged = snapshot(&json!({"records":audits.into_values().collect::<Vec<_>>()}))?;
        for c in &mut catalogs {
            c.materials = merged.clone();
        }
        let selected = encoded::parse_json(selection.bytes())?;
        need(
            field(&selected, "regionMapOrigin")? == &json!([320, 0, 240]),
            "riverbank original rebase",
        )?;
        let joins = JoinSources::with_exact_case_aliases(lod_table, documents)?;
        let source_context = json!({"sources":sources});
        let mut places = Vec::new();
        let mut normalized = Vec::new();
        for (i, row) in array(&selected, "placements")?.iter().enumerate() {
            let physical = text(row, "resolvedModel")?;
            let hash = *models
                .get(physical)
                .ok_or(Error::Invalid("missing requested original model catalog"))?;
            let chain = array(row, "transformChain")?;
            let leaf = chain
                .last()
                .ok_or(Error::Invalid("empty riverbank chain"))?;
            let checked = original_chain_join(
                &source_context,
                row,
                text(leaf, "entity")?,
                physical,
                hash,
                &joins,
            )?;
            let offset = vector(field(row, "offset")?)?;
            let owner = owner(row, offset)?;
            let kind = text(row, "kind")?;
            need(
                matches!(kind, "preset" | "cluster"),
                "riverbank placement kind",
            )?;
            let mut nodes = Vec::new();
            if let Some(parent) = checked.parent {
                nodes.push(parent);
            }
            nodes.push(
                json!({"source":checked.source,"sha256":checked.preset_sha,"entity":checked.entity,
    "modelComponentIndex":checked.model_index,"transformComponentIndex":checked.transform_index,
    "lodTableSha256":checked.lod.table_sha256}),
            );
            places.push(Placement {identity:digest(&json!({"profile":PROFILE,"selectionSha256":SELECTION_SHA,"row":i,"sourceRecord":row}))?,
    row:i as u32,original:row.clone(),nodes:Value::Array(nodes),model_sha:hash,owner});
            let mut p = row.clone();
            p["placement"] = row.clone();
            p["offsetWorld"] = json!([offset[0] - 320., offset[1], offset[2] - 240.]);
            p["retainedWindowOwner"] = json!(owner);
            normalized.push(p);
        }
        let mut rooms = Vec::new();
        for row in array(&selected, "ground")? {
            let world = array(row, "world")?;
            need(world.len() == 4, "ground matrix rows")?;
            let mut m = [[0.; 4]; 4];
            for i in 0..4 {
                let r = world[i].as_array().ok_or(Error::Invalid("ground matrix"))?;
                need(r.len() == 4, "ground matrix columns")?;
                for j in 0..4 {
                    m[i][j] = r[j]
                        .as_f64()
                        .filter(|v| v.is_finite())
                        .ok_or(Error::Invalid("ground finite matrix"))?;
                    if i < 3 && i != j {
                        need(m[i][j] == 0., "ground off-diagonal unsupported")?;
                    }
                }
            }
            need(m[3][3] == 1., "ground affine matrix")?;
            let owner = owner(row, [m[3][0], m[3][1], m[3][2]])?;
            let physical = text(row, "resolvedModel")?;
            let hash = *models
                .get(physical)
                .ok_or(Error::Invalid("ground original model"))?;
            let i = places.len();
            places.push(Placement{identity:digest(&json!({"profile":PROFILE,"selectionSha256":SELECTION_SHA,"groundRow":i-normalized.len(),"sourceRecord":row}))?,
    row:i as u32,original:row.clone(),nodes:json!([]),model_sha:hash,owner});
            rooms.push(json!({"model":physical,"scale":[m[0][0],m[1][1],m[2][2]],
    "offsetWorld":[m[3][0]-320.,m[3][1],m[3][2]-240.],"retainedWindowOwner":owner,"sourceRecord":row}));
        }
        let assembly = snapshot(
            &json!({"profile":PROFILE,"selectionSha256":SELECTION_SHA,"anchorSha256":ANCHOR_SHA,
   "placements":normalized,"roomGround":rooms,"biomes":biomes,"sources":source_context["sources"]}),
        )?;
        let input = SceneInput {
            assembly,
            anchor,
            catalogs,
        };
        Ok(Self {
            inner: Arc::new(Cohort {
                input,
                selection,
                placements: places,
                biomes: json!(biomes),
                _sources: joins,
            }),
        })
    }
    pub fn assembly(&self) -> &Snapshot {
        &self.inner.input.assembly
    }
    pub fn selection(&self) -> &Snapshot {
        &self.inner.selection
    }
    pub fn placements(&self) -> &[Placement] {
        &self.inner.placements
    }
    pub fn biome_declarations(&self) -> &Value {
        &self.inner.biomes
    }
    pub fn terrain(&self, source: SourceCapability) -> Result<TerrainScene> {
        Ok(TerrainScene::new(source, self.inner.input.clone())?)
    }
    pub fn producers(
        &self,
        source: SourceCapability,
        store: SnapshotStore,
        scratch: StagingBudget,
        original: OriginalInputs,
        shaders: ShaderInputs,
        geometry: BankGeometryStore,
    ) -> Result<RiverbankProducer> {
        // Real models are authenticated by the unchanged source decoder on prepare;
        // known requested omissions must not change the selected scene silently.
        for p in &self.inner.placements {
            let name = text(&p.original, "resolvedModel")?;
            let s = original
                .models
                .get(name)
                .ok_or(Error::Invalid("missing requested original riverbank model"))?;
            need(
                s.sha256() == p.model_sha,
                "riverbank actual original model hash",
            )?;
        }
        let bank = BankProducer::for_riverbank(
            source.clone(),
            store.clone(),
            scratch.clone(),
            self.inner.input.clone(),
            original.clone(),
            Profile::Standard,
            &[],
            geometry.clone(),
        )?;
        let foliage = FoliageProducer::for_riverbank(
            source.clone(),
            store,
            scratch,
            self.inner.input.clone(),
            original,
            shaders,
            geometry,
        )?;
        Ok(RiverbankProducer {
            cohort: self.clone(),
            source,
            bank,
            foliage,
        })
    }
}
fn owner(row: &Value, offset: [f64; 3]) -> Result<[i32; 2]> {
    let cell = if let Some(v) = row.get("cell") {
        let a = v.as_array().ok_or(Error::Invalid("riverbank cell"))?;
        need(a.len() == 2, "riverbank cell length")?;
        [
            a[0].as_i64()
                .ok_or(Error::Invalid("riverbank cell integer"))? as f64,
            a[1].as_i64()
                .ok_or(Error::Invalid("riverbank cell integer"))? as f64,
        ]
    } else {
        [(offset[0] / 80.).floor(), (offset[2] / 80.).floor()]
    };
    Ok([
        if cell[0] < 6. { 32 } else { 48 },
        if cell[1] < 4. { 16 } else { 32 },
    ])
}
#[derive(Clone)]
pub struct RiverbankProducer {
    cohort: RiverbankInputs,
    source: SourceCapability,
    bank: BankProducer,
    foliage: FoliageProducer,
}
impl RiverbankProducer {
    pub fn bank_plan(&self, window: [i32; 2]) -> Result<BankPlan> {
        need(WINDOWS.contains(&window), "riverbank window")?;
        self.bank.plan(window[0], window[1])
    }
    pub fn foliage_plan(&self, window: [i32; 2]) -> Result<FoliagePlan> {
        need(WINDOWS.contains(&window), "riverbank window")?;
        self.foliage.plan(window[0], window[1])
    }
    pub fn prepare_bank(&self, plan: BankPlan, ticket: Ticket) -> Result<RiverbankProduct> {
        let product = Arc::new(self.bank.prepare(plan, ticket.clone())?);
        self.finish(Product::Bank(product), ticket)
    }
    pub fn prepare_foliage(&self, plan: FoliagePlan, ticket: Ticket) -> Result<RiverbankProduct> {
        let product = Arc::new(self.foliage.prepare(plan, ticket.clone())?);
        self.finish(Product::Foliage(product), ticket)
    }
    fn finish(&self, product: Product, ticket: Ticket) -> Result<RiverbankProduct> {
        let (input, source, actual) = product.bank().riverbank_context()?;
        need(
            source.same_owner(&self.source)
                && input.assembly.sha256() == self.cohort.assembly().sha256(),
            "riverbank source owner",
        )?;
        source.check_ticket(&ticket)?;
        need(
            actual.key() == ticket.key() && actual.content() == ticket.content(),
            "riverbank exact ticket",
        )?;
        for d in product.bank().draws()? {
            let p = self
                .cohort
                .placements()
                .get(d.instance as usize)
                .ok_or(Error::Invalid("riverbank draw row"))?;
            need(
                text(&p.original, "resolvedModel")? == d.source
                    && p.model_sha == d.geometry().source_sha256(),
                "riverbank draw source association",
            )?;
        }
        Ok(RiverbankProduct {
            inner: Arc::new(ProductOwner {
                product,
                cohort: self.cohort.clone(),
            }),
        })
    }
}
enum Product {
    Bank(Arc<BankProduct>),
    Foliage(Arc<FoliageProduct>),
}
impl Product {
    fn bank(&self) -> &BankProduct {
        match self {
            Self::Bank(p) => p,
            Self::Foliage(p) => p.riverbank_bank(),
        }
    }
}
struct ProductOwner {
    product: Product,
    cohort: RiverbankInputs,
}
#[derive(Clone)]
pub struct RiverbankProduct {
    inner: Arc<ProductOwner>,
}
impl RiverbankProduct {
    /// Exact current source/ticket of this profile, not a Water or world token.
    pub fn source_ticket(&self) -> Result<(SourceCapability, Ticket)> {
        let (_, source, ticket) = self.inner.product.bank().riverbank_context()?;
        Ok((source, ticket))
    }
    pub fn pin(&self) -> Result<crate::authority::Pin> {
        self.inner.product.bank().pin()
    }
    pub fn check(&self) -> Result<()> {
        self.inner.product.bank().check()
    }
    pub fn draws(&self) -> Result<Vec<RiverbankDraw>> {
        self.check()?;
        Ok((0..self.inner.product.bank().draws()?.len())
            .map(|index| RiverbankDraw {
                product: self.clone(),
                index,
            })
            .collect())
    }
    pub fn exclusions(&self) -> Result<&[bank::Exclusion]> {
        self.check()?;
        Ok(self.inner.product.bank().exclusions())
    }
    pub fn required_providers(&self) -> &'static [&'static str] {
        &[
            "original variant and complete material/frame banks",
            "actual current lighting/cache/opaque/depth inputs",
            "original shader/pass and renderer allocation lifetime",
            "world/seed/biome generation and publication",
        ]
    }
}
#[derive(Clone)]
pub struct RiverbankDraw {
    product: RiverbankProduct,
    index: usize,
}
impl RiverbankDraw {
    pub fn check(&self) -> Result<()> {
        self.product.check()
    }
    pub fn draw(&self) -> Result<&bank::BankDraw> {
        self.product
            .inner
            .product
            .bank()
            .draws()?
            .get(self.index)
            .ok_or(Error::Invalid("riverbank draw index"))
    }
    pub fn placement(&self) -> Result<&Placement> {
        let d = self.draw()?;
        self.product
            .inner
            .cohort
            .placements()
            .get(d.instance as usize)
            .ok_or(Error::Invalid("riverbank placement index"))
    }
    pub fn stable_draw_identity(&self) -> Result<[u8; 32]> {
        let d = self.draw()?;
        digest(
            &json!({"placement":self.placement()?.identity(),"part":d.part,"group":d.geometry().topology_group()}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_profile_pin_rejects_changed_content() {
        let s = snapshot(&json!({"regionMapOrigin":[320,0,240]})).unwrap();
        assert!(sha(&s, SELECTION_SHA).is_err());
        assert!(sha(&s, ANCHOR_SHA).is_err());
    }
    #[test]
    fn original_window_policy_preserves_cell_precedence_and_cluster_offset() {
        assert_eq!(
            owner(&json!({"cell":[5,2]}), [480., 0., 320.]).unwrap(),
            [32, 16]
        );
        assert_eq!(owner(&json!({}), [480., 0., 320.]).unwrap(), [48, 32]);
        for value in [json!(null), json!([5]), json!([5.5, 2]), json!([5, "2"])] {
            assert!(owner(&json!({"cell":value}), [400., 0., 160.]).is_err());
        }
        for value in [json!([1, 2]), json!([1, "2", 3]), json!(null)] {
            assert!(vector(&value).is_err());
        }
    }
}
