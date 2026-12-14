//! Typed piece assembly (928b): the compact runtime form of [`super::assembly::assemble`].
//!
//! A piece assembly is a list of placements of expanded HD definitions. Every row an
//! expansion produces (model rows, entity rows, transform chains, raw components) is
//! immutable original data, built once per definition and shared by `Arc` between all
//! pieces of an engine ([`super::assembly::ExpansionCache`]). A piece only holds, per
//! placement, the shared row, the integer translation of its tile/cluster and the
//! shared provenance of its `add` call.
//!
//! [`AssembledPiece::to_json`] emits the legacy JSON manifest (the from_window_sources
//! `assembly.json` shape, byte-equal to the former Value assembler); it exists for the
//! equality tests and reference tools. [`AssembledPiece::from_json`] is the reverse
//! *consumer view* of such a manifest (region-5 `assembly.json`, fixtures): it fills the
//! fields the downstream stages read and keeps each JSON row verbatim for re-emission;
//! receipts (`sources`, `issues`, `summary`, ...) are not parsed.
//!
//! Downstream readers (fields): window scene (placements: model, chain transforms,
//! offset, kind, `visibleLayers`/`shadowMask`; room ground), stamps (entities:
//! `TerrainStampDefinitionComponent`, chain, offset, placement), piece environment
//! (biomes, entities: `VisualDataBoxDefinitionComponent`, top chain link, cell), piece
//! VFX (entities with `VfxDefinitionComponent`), reflective planes (placements of plane
//! models, room ground), ground (entities: `PhysicsBodyDefinitionComponent`;
//! placements), map_pieces (`units`).
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::Arc;

/// loadperf Report 82: precomputed component flags on `EntityRow` + contiguous preset-cell /
/// fast-pointer-hasher skips in `PieceVfx`, `AreaIndex::from_piece_direct`, and `PiecePlanes`
/// (cuts Act III 182k-entity `PieceScene` `vfx` + `env` scans from ~640 ms to < 30 ms).
/// Off: `D2R_ENTITY_FLAGS=0`.
pub const ENTITY_FLAGS_ENV: &str = "D2R_ENTITY_FLAGS";
pub const ROW_HAS_VFX: u8 = 1 << 0;
pub const ROW_HAS_VISUAL_BOX: u8 = 1 << 1;
pub const ROW_HAS_STAMP: u8 = 1 << 2;
/// receives_decals: the row has a `DecalDefinitionComponent` (always computed; not gated by the fast-flag switch).
pub const ROW_HAS_DECAL: u8 = 1 << 3;

pub fn entity_flags_fast_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var(ENTITY_FLAGS_ENV).map_or(true, |v| v.trim() != "0"))
}

pub(crate) fn compute_row_flags(components: &[Value]) -> u8 {
    let mut f = 0u8;
    let mut seen_stamp = false;
    for c in components {
        match c["type"].as_str() {
            Some("VfxDefinitionComponent") => f |= ROW_HAS_VFX,
            Some("VisualDataBoxDefinitionComponent") => f |= ROW_HAS_VISUAL_BOX,
            Some("DecalDefinitionComponent") => f |= ROW_HAS_DECAL,
            Some("TerrainStampDefinitionComponent") if !seen_stamp => {
                seen_stamp = true;
                let unused = ["layerIndexR", "layerIndexG", "layerIndexB"]
                    .iter()
                    .all(|k| c[*k].as_u64() == Some(0xffff_ffff));
                if !unused {
                    f |= ROW_HAS_STAMP;
                }
            }
            _ => {}
        }
    }
    f
}

/// Zero-dependency fast integer/pointer hasher (Fx-style multiply-xor) for internal `usize` /
/// `(usize, usize)` pointer dedup tables on 182k-entity scans (avoids SipHash-1-3 overhead).
#[derive(Default)]
pub struct PtrHasher(u64);

impl Hasher for PtrHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        const K: u64 = 0x517c_c1b7_2722_0a95;
        let mut chunks = bytes.chunks_exact(8);
        for c in &mut chunks {
            let word = u64::from_ne_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]);
            self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(K);
        }
        let rem = chunks.remainder();
        if !rem.is_empty() {
            let mut tail = 0u64;
            for (i, &b) in rem.iter().enumerate() {
                tail |= (b as u64) << (i * 8);
            }
            self.0 = (self.0.rotate_left(5) ^ tail).wrapping_mul(K);
        }
    }
    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.0 = (self.0.rotate_left(5) ^ (i as u64)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

pub type PtrHashSet<K> = HashSet<K, BuildHasherDefault<PtrHasher>>;
pub type PtrHashMap<K, V> = HashMap<K, V, BuildHasherDefault<PtrHasher>>;

/// One transform chain link `{"source","entity","id","transform"}` (a JSON object
/// shared by every chain that passes through it).
pub type Link = Arc<Value>;
/// Transform chain, outermost definition first.
pub type Chain = Arc<[Link]>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PlacementKind {
    /// lvlprest preset tile (`kind: "preset"`).
    Preset,
    /// Substitution cluster (`kind: "cluster"`).
    Cluster,
    /// Anything else (absent or another string; only in JSON input).
    Other,
}

/// Provenance of one `add` call (shared by every row it placed).
#[derive(Debug, PartialEq)]
pub struct Provenance {
    /// The JSON `placement` object (`Null` when a JSON row had none).
    pub value: Value,
    pub kind: PlacementKind,
}
impl Provenance {
    pub fn new(value: Value) -> Self {
        let kind = match value["kind"].as_str() {
            Some("preset") => PlacementKind::Preset,
            Some("cluster") => PlacementKind::Cluster,
            _ => PlacementKind::Other,
        };
        Self { value, kind }
    }
    pub fn is_preset(&self) -> bool {
        self.kind == PlacementKind::Preset
    }
    /// `placement.cell` (presets), `Null` otherwise.
    pub fn cell(&self) -> &Value {
        &self.value["cell"]
    }
}

/// `offsetWorld`: integer HD units (every assembler row), or a JSON value as given.
#[derive(Clone, Debug, PartialEq)]
pub enum Offset {
    Int([i64; 3]),
    Json(Value),
}
impl Offset {
    pub fn to_value(&self) -> Value {
        match self {
            Self::Int(o) => json!(o),
            Self::Json(v) => v.clone(),
        }
    }
    /// The three components as f64 (`None` unless a 3-number vector).
    pub fn f64s(&self) -> Option<[f64; 3]> {
        match self {
            Self::Int(o) => Some(o.map(|v| v as f64)),
            Self::Json(v) => {
                let a = v.as_array().filter(|a| a.len() == 3)?;
                Some([a[0].as_f64()?, a[1].as_f64()?, a[2].as_f64()?])
            }
        }
    }
    fn from_json(v: Option<&Value>) -> Self {
        match v {
            Some(Value::Array(a)) if a.len() == 3 && a.iter().all(|x| x.is_i64()) => {
                Self::Int([a[0].as_i64().unwrap_or(0), a[1].as_i64().unwrap_or(0), a[2].as_i64().unwrap_or(0)])
            }
            Some(v) => Self::Json(v.clone()),
            None => Self::Json(Value::Null),
        }
    }
}

/// A model row of an expanded definition (one per `ModelDefinitionComponent` whose
/// model is installed).
#[derive(Debug)]
pub struct ModelRow {
    /// Installed model path (game path, lower case).
    pub resolved_model: Arc<str>,
    /// The `ModelDefinitionComponent`.
    pub model: Value,
    pub chain: Chain,
    /// All components of the owning entity (shared with its entity row).
    pub components: Arc<[Value]>,
    /// JSON input rows only: the row as given.
    raw: Option<Value>,
}
impl ModelRow {
    /// `model.visibleLayers`.
    pub fn visible_layers(&self) -> Option<u64> {
        self.model["visibleLayers"].as_u64()
    }
    /// `model.shadowMask`.
    pub fn shadow_mask(&self) -> Option<u64> {
        self.model["shadowMask"].as_u64()
    }
    /// `model.lightMask` (the instance light mask the object CB builder writes to PS
    /// CB2[20].x; RESEARCH 1.4).
    pub fn light_mask(&self) -> Option<u64> {
        self.model["lightMask"].as_u64()
    }
}

/// An entity row of an expanded definition (every entity, nested prefabs included).
#[derive(Debug)]
pub struct EntityRow {
    /// Entity `name` (JSON value as authored).
    pub entity: Value,
    pub id: Value,
    /// Definition file holding the entity.
    pub source: Arc<str>,
    pub chain: Chain,
    pub components: Arc<[Value]>,
    /// loadperf Report 82: precomputed component presence bitmask (`ROW_HAS_VFX`, `ROW_HAS_VISUAL_BOX`).
    pub flags: u8,
    raw: Option<Value>,
}
impl EntityRow {
    /// First component of type `ty`.
    pub fn component(&self, ty: &str) -> Option<&Value> {
        self.components.iter().find(|c| c["type"] == ty)
    }
    pub fn has_component(&self, ty: &str) -> bool {
        self.component(ty).is_some()
    }
}

/// A placed model row.
#[derive(Clone, Debug)]
pub struct Placement {
    pub row: Arc<ModelRow>,
    pub offset: Offset,
    pub placement: Arc<Provenance>,
}
/// A placed entity row.
#[derive(Clone, Debug)]
pub struct Entity {
    pub row: Arc<EntityRow>,
    pub offset: Offset,
    pub placement: Arc<Provenance>,
}

/// Serializes a chain as the JSON array of its links (no copy).
#[derive(Clone, Copy)]
pub struct ChainRef<'a>(pub &'a [Link]);
impl serde::Serialize for ChainRef<'_> {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(self.0.iter().map(|l| &**l))
    }
}

fn chain_json(c: &[Link]) -> Value {
    Value::Array(c.iter().map(|l| (**l).clone()).collect())
}

fn placed(mut row: Map<String, Value>, offset: &Offset, placement: &Provenance) -> Value {
    row.insert("offsetWorld".into(), offset.to_value());
    row.insert("placement".into(), placement.value.clone());
    Value::Object(row)
}

impl Placement {
    pub fn chain_json(&self) -> Value {
        chain_json(&self.row.chain)
    }
    /// The legacy JSON row (`resolvedModel, model, transformChain, components,
    /// offsetWorld, placement`).
    pub fn to_value(&self) -> Value {
        if let Some(r) = &self.row.raw {
            return r.clone();
        }
        let r = &self.row;
        let row = json!({"resolvedModel": &*r.resolved_model, "model": r.model, "transformChain": chain_json(&r.chain),
            "components": Value::Array(r.components.to_vec())});
        placed(row.as_object().cloned().unwrap_or_default(), &self.offset, &self.placement)
    }
}
impl Entity {
    pub fn chain_json(&self) -> Value {
        chain_json(&self.row.chain)
    }
    /// The legacy JSON row (`entity, id, source, transformChain, components,
    /// offsetWorld, placement`).
    pub fn to_value(&self) -> Value {
        if let Some(r) = &self.row.raw {
            return r.clone();
        }
        let r = &self.row;
        let row = json!({"entity": r.entity, "id": r.id, "source": &*r.source, "transformChain": chain_json(&r.chain),
            "components": Value::Array(r.components.to_vec())});
        placed(row.as_object().cloned().unwrap_or_default(), &self.offset, &self.placement)
    }
}

/// Issue records in order: shared runs of an expansion, or the assembly's own.
#[derive(Clone, Debug)]
pub enum Issues {
    Shared(Arc<[Value]>),
    Own(Value),
}

/// Typed assembly of one piece (or a joined fixture). Immutable; share via `Arc`.
#[derive(Clone, Debug, Default)]
pub struct AssembledPiece {
    pub layout_seed: Value,
    pub origin_tile: [i64; 2],
    pub extent_world: [i64; 2],
    pub source_layout_sha256: String,
    /// Unique placements (alias suppression applied), encounter order.
    pub placements: Vec<Placement>,
    /// Every placed entity row, encounter order.
    pub entities: Vec<Entity>,
    /// Interior room ground rows (`cell, model, offsetWorld, scale, heightStatus, floor,
    /// wall, tileType`), as JSON objects.
    pub room_ground: Vec<Value>,
    /// One biome record per expanded definition (`source, biomeFilename,
    /// perTileBiomeOverrides, specialTiles`), first-use order.
    pub biomes: Vec<Arc<Value>>,
    /// The layout's `units` (object/monster presets of the piece).
    pub units: Value,
    /// Definition path -> SHA-256 of every definition file read.
    pub sources: BTreeMap<Arc<str>, Arc<str>>,
    pub issues: Vec<Issues>,
    pub missing_presets: Vec<Value>,
    /// Distinct definitions expanded (= biome records).
    pub definitions: usize,
}

impl AssembledPiece {
    /// Number of issue records.
    pub fn issue_count(&self) -> usize {
        self.issues.iter().map(|i| if let Issues::Shared(s) = i { s.len() } else { 1 }).sum()
    }
    pub fn issues(&self) -> impl Iterator<Item = &Value> {
        self.issues.iter().flat_map(|i| match i {
            Issues::Shared(s) => s.iter().collect::<Vec<_>>(),
            Issues::Own(v) => vec![v],
        })
    }

    /// Bytes this piece owns (placement/entity slots, room ground, own issues); the
    /// shared rows are counted once in the expansion cache.
    pub fn owned_bytes(&self) -> usize {
        use std::mem::size_of;
        self.placements.capacity() * size_of::<Placement>()
            + self.entities.capacity() * size_of::<Entity>()
            + self.room_ground.iter().map(value_bytes).sum::<usize>()
            + self.missing_presets.iter().map(value_bytes).sum::<usize>()
            + value_bytes(&self.units)
            + self.biomes.capacity() * size_of::<Arc<Value>>()
            + self.sources.len() * (size_of::<(Arc<str>, Arc<str>)>() + 32)
            + self.issues.iter().map(|i| if let Issues::Own(v) = i { value_bytes(v) } else { 16 }).sum::<usize>()
    }

    /// The legacy JSON manifest (from_window_sources `assembly.json` shape; byte-equal to the
    /// former Value assembler).
    pub fn to_json(&self) -> Value {
        let unique: Vec<Value> = self.placements.iter().map(Placement::to_value).collect();
        let entities: Vec<Value> = self.entities.iter().map(Entity::to_value).collect();
        let unique_models: std::collections::HashSet<&str> = self.placements.iter().map(|p| &*p.row.resolved_model).collect();
        let mut counts: BTreeMap<String, u64> = BTreeMap::new();
        for e in &self.entities {
            for c in e.row.components.iter() {
                *counts.entry(c["type"].as_str().unwrap_or("").to_string()).or_default() += 1;
            }
        }
        let sources: Map<String, Value> =
            self.sources.iter().map(|(k, v)| (k.to_string(), json!({"sha256": &**v, "path": &**k}))).collect();
        let issues: Vec<Value> = self.issues().cloned().collect();
        let summary = json!({"modelInstances": unique.len() + self.room_ground.len(), "uniqueModels": unique_models.len(),
            "sourceDefinitions": self.definitions, "biomeDefinitions": self.biomes.len(), "issues": issues.len(),
            "missingPresets": self.missing_presets.len(), "allEntityInstances": entities.len(), "componentCounts": counts});
        json!({"version": 1, "layoutSeed": self.layout_seed, "originTile": self.origin_tile,
            "extentWorld": self.extent_world,
            "sourceLayoutSHA256": self.source_layout_sha256,
            "placements": unique, "entities": entities, "roomGround": self.room_ground,
            "biomes": self.biomes.iter().map(|b| (**b).clone()).collect::<Vec<_>>(),
            "units": self.units, "sources": Value::Object(sources), "issues": issues, "missingPresets": self.missing_presets,
            "claims": {"sourceSelectedPlacements": true, "nativeSeedParity": false, "runtimeLoaded": false,
                "fullMaterialCoverage": false, "biomeDistributionParity": false, "closedRiverEndpoints": false},
            "summary": summary})
    }

    /// Consumer view of a JSON assembly manifest (see module docs). Rows are kept
    /// verbatim for re-emission; absent `offsetWorld`/`placement` read as `null`.
    /// Fails only on a placement without a string `resolvedModel`.
    pub fn from_json(a: &Value) -> Result<Self, String> {
        let arr = |k: &str| a[k].as_array().map(Vec::as_slice).unwrap_or(&[]);
        let chain = |r: &Value| -> Chain { r["transformChain"].as_array().map(|c| c.iter().cloned().map(Arc::new).collect()).unwrap_or_else(|| Arc::from([])) };
        let comps = |r: &Value| -> Arc<[Value]> { r["components"].as_array().map(|c| c.as_slice().into()).unwrap_or_else(|| Arc::from([])) };
        let prov = |r: &Value| Arc::new(Provenance::new(r.get("placement").cloned().unwrap_or(Value::Null)));
        let placements = arr("placements")
            .iter()
            .map(|p| {
                let model = p["resolvedModel"].as_str().ok_or("placement resolvedModel")?;
                Ok(Placement {
                    row: Arc::new(ModelRow {
                        resolved_model: model.into(),
                        model: p["model"].clone(),
                        chain: chain(p),
                        components: comps(p),
                        raw: Some(p.clone()),
                    }),
                    offset: Offset::from_json(p.get("offsetWorld")),
                    placement: prov(p),
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let entities = arr("entities")
            .iter()
            .map(|e| {
                let components = comps(e);
                let flags = compute_row_flags(&components);
                Entity {
                    row: Arc::new(EntityRow {
                        entity: e["entity"].clone(),
                        id: e["id"].clone(),
                        source: e["source"].as_str().unwrap_or_default().into(),
                        chain: chain(e),
                        components,
                        flags,
                        raw: Some(e.clone()),
                    }),
                    offset: Offset::from_json(e.get("offsetWorld")),
                    placement: prov(e),
                }
            })
            .collect();
        let int2 = |k: &str| [a[k][0].as_i64().unwrap_or(0), a[k][1].as_i64().unwrap_or(0)];
        Ok(Self {
            layout_seed: a["layoutSeed"].clone(),
            origin_tile: int2("originTile"),
            extent_world: int2("extentWorld"),
            source_layout_sha256: a["sourceLayoutSHA256"].as_str().unwrap_or_default().into(),
            placements,
            entities,
            room_ground: arr("roomGround").to_vec(),
            biomes: arr("biomes").iter().cloned().map(Arc::new).collect(),
            units: a.get("units").cloned().unwrap_or(Value::Null),
            definitions: arr("biomes").len(),
            ..Self::default()
        })
    }
}

/// Approximate heap bytes of a JSON value (allocation sizes, no allocator overhead).
pub fn value_bytes(v: &Value) -> usize {
    const NODE: usize = std::mem::size_of::<Value>();
    match v {
        Value::String(s) => s.capacity(),
        Value::Array(a) => a.capacity() * NODE + a.iter().map(value_bytes).sum::<usize>(),
        // BTreeMap: ~ key String + Value per entry plus node overhead.
        Value::Object(o) => o.iter().map(|(k, v)| k.capacity() + 24 + NODE + 16 + value_bytes(v)).sum(),
        _ => 0,
    }
}

/// Builders used by the assembler (crate-internal).
impl ModelRow {
    pub(super) fn new(resolved_model: Arc<str>, model: Value, chain: Chain, components: Arc<[Value]>) -> Self {
        Self { resolved_model, model, chain, components, raw: None }
    }
    pub(super) fn heap_bytes(&self) -> usize {
        std::mem::size_of::<Self>() + self.resolved_model.len() + value_bytes(&self.model)
    }
}
impl EntityRow {
    pub(super) fn new(entity: Value, id: Value, source: Arc<str>, chain: Chain, components: Arc<[Value]>) -> Self {
        let flags = compute_row_flags(&components);
        Self { entity, id, source, chain, components, flags, raw: None }
    }
    pub(super) fn heap_bytes(&self) -> usize {
        std::mem::size_of::<Self>() + value_bytes(&self.entity) + value_bytes(&self.id)
    }
}

#[cfg(test)]
mod entity_flags_tests {
    use super::*;

    #[test]
    fn entity_row_flags_and_ptr_tables() {
        let vfx_comps: Arc<[Value]> = vec![
            json!({"type": "TransformDefinitionComponent"}),
            json!({"type": "VfxDefinitionComponent", "filename": "data/hd/vfx/test.particles"}),
        ]
        .into();
        let box_comps: Arc<[Value]> = vec![
            json!({"type": "VisualDataBoxDefinitionComponent", "extents": {"x": 4, "y": 4, "z": 4}}),
        ]
        .into();
        let both_comps: Arc<[Value]> = vec![
            json!({"type": "VfxDefinitionComponent", "filename": "a"}),
            json!({"type": "VisualDataBoxDefinitionComponent"}),
        ]
        .into();
        let plain_comps: Arc<[Value]> = vec![json!({"type": "ModelDefinitionComponent"})].into();

        let r_vfx = EntityRow::new(json!("v"), json!(1), "s".into(), Arc::from([]), vfx_comps);
        let r_box = EntityRow::new(json!("b"), json!(2), "s".into(), Arc::from([]), box_comps);
        let r_both = EntityRow::new(json!("vb"), json!(3), "s".into(), Arc::from([]), both_comps);
        let r_plain = EntityRow::new(json!("p"), json!(4), "s".into(), Arc::from([]), plain_comps);

        assert_eq!(r_vfx.flags, ROW_HAS_VFX);
        assert_eq!(r_box.flags, ROW_HAS_VISUAL_BOX);
        assert_eq!(r_both.flags, ROW_HAS_VFX | ROW_HAS_VISUAL_BOX);
        assert_eq!(r_plain.flags, 0);

        let mut set: PtrHashSet<(usize, usize)> = PtrHashSet::default();
        assert!(set.insert((0x1000, 0x2000)));
        assert!(!set.insert((0x1000, 0x2000)));
        assert!(set.insert((0x1000, 0x2008)));
        let mut map: PtrHashMap<usize, u32> = PtrHashMap::default();
        map.insert(0x3000, 42);
        assert_eq!(map.get(&0x3000), Some(&42));
        assert_eq!(map.get(&0x3008), None);

        // Verify from_json also populates flags identically.
        let manifest = json!({
            "layoutSeed": 1,
            "originTile": [0, 0],
            "extentWorld": [10, 10],
            "sourceLayoutSHA256": "abc",
            "placements": [],
            "entities": [
                {"entity": "v", "id": 1, "source": "s", "transformChain": [], "components": [{"type": "VfxDefinitionComponent"}], "offsetWorld": [0, 0, 0], "placement": {"kind": "preset"}},
                {"entity": "p", "id": 2, "source": "s", "transformChain": [], "components": [{"type": "TransformDefinitionComponent"}], "offsetWorld": [0, 0, 0], "placement": {"kind": "preset"}}
            ],
            "roomGround": [],
            "biomes": []
        });
        let piece = AssembledPiece::from_json(&manifest).unwrap();
        assert_eq!(piece.entities[0].row.flags, ROW_HAS_VFX);
        assert_eq!(piece.entities[1].row.flags, 0);
    }
}
