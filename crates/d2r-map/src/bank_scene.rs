//! Checked original-source BankProduct scene inputs. No ReadyWindow or draw permit.
//!
//! The initial join profile supports two explicitly proved original LOD0
//! declarations. An explicit opt-in profile resolves original LOD0 through the
//! pinned source table and the product's own verified model catalog. Both require
//! direct preset entity chains. A separate opt-in supports exactly two original
//! prefab nodes. Unproved requests fail closed.
//! Geometry/material payloads remain owned by the SAME product/domain pin.
use crate::{
    authority::{Pin, SourceCapability, Ticket, parse_sha},
    bank::{BankProduct, Error, GeometryView, MaterialBinding, Result},
    encoded,
    snapshot::Snapshot,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub const ORIGINAL_LOD_TABLE_SHA: &str =
    "7a3c1d6f01ad3ff1e6307b2ec11c4e34a9948155cd963529a8a82fc1e71bb88b";
const PROFILES: [(&str, &str, &str); 2] = [
    (
        "data/hd/env/model/act1/outdoors/act1_outdoors_stones/fieldstone06.model",
        "data/hd/env/model/act1/outdoors/act1_outdoors_stones/fieldstone06_lod0.model",
        "2d37efc853422d92ee277ad7304b68bc5f6c6d0ea4c22a67c4abb2d184db107c",
    ),
    (
        "data/hd/env/model/act1/outdoors/act1_outdoors_stones/boulder04.model",
        "data/hd/env/model/act1/outdoors/act1_outdoors_stones/boulder04_lod0.model",
        "8860c457ea889e64d618bf6506f19a6ba745cc2760ca2a04b62fef9337a2e4eb",
    ),
];

fn need(v: bool, why: &'static str) -> Result<()> {
    if v { Ok(()) } else { Err(Error::Invalid(why)) }
}
fn field<'a>(v: &'a Value, name: &str) -> Result<&'a Value> {
    v.as_object()
        .and_then(|o| o.get(name))
        .ok_or(Error::Invalid("scene required field"))
}
fn text<'a>(v: &'a Value, name: &str) -> Result<&'a str> {
    field(v, name)?
        .as_str()
        .ok_or(Error::Invalid("scene source string"))
}
fn array<'a>(v: &'a Value, name: &str) -> Result<&'a Vec<Value>> {
    field(v, name)?
        .as_array()
        .ok_or(Error::Invalid("scene source array"))
}
fn digest(v: &Value) -> Result<[u8; 32]> {
    let b = serde_json::to_vec(v).map_err(|_| Error::Invalid("scene identity serialization"))?;
    Ok(Sha256::digest(b).into())
}
fn canonical(s: &str) -> Result<()> {
    need(
        s.starts_with("data/")
            && s.is_ascii()
            && s == s.to_ascii_lowercase()
            && !s.chars().any(|c| matches!(c, '\\' | ':' | '\0'))
            && !s.split('/').any(|s| s.is_empty() || s == "." || s == ".."),
        "canonical scene resource",
    )
}

/// A caller explicitly requests an assembly placement and original mesh part.
/// This is selection intent, not an identity/admission capability.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DrawRequest {
    pub placement_index: u32,
    pub part: String,
}

/// Acquired immutable sources; source authority still comes only from the product.
pub struct JoinSources {
    lod_table: Snapshot,
    presets: BTreeMap<String, Snapshot>,
    policy: ResolutionPolicy,
}
#[derive(Clone, Copy)]
enum ResolutionPolicy {
    FixedTwo,
    OriginalProductCatalog,
    OriginalProductCatalogPrefabs,
    ExactCaseAliases,
}
impl ResolutionPolicy {
    fn name(self) -> &'static str {
        match self {
            Self::FixedTwo => "original-lod0-two-source24/v1",
            Self::OriginalProductCatalog => "original-lod0-verified-product-catalog24/v1",
            Self::OriginalProductCatalogPrefabs => "original-lod0-two-node-prefab24/v1",
            Self::ExactCaseAliases => "selection29-two-exact-case-aliases37/v1",
        }
    }
}
impl JoinSources {
    pub fn new(lod_table: Snapshot, presets: BTreeMap<String, Snapshot>) -> Result<Self> {
        need(
            lod_table.len() == 5_554_500
                && lod_table.sha256() == parse_sha(ORIGINAL_LOD_TABLE_SHA)?,
            "original LOD table version",
        )?;
        need(
            !presets.is_empty() && presets.len() <= 128,
            "scene preset count",
        )?;
        for name in presets.keys() {
            canonical(name)?;
        }
        Ok(Self {
            lod_table,
            presets,
            policy: ResolutionPolicy::FixedTwo,
        })
    }
    /// Explicit original-table resolution; model/catalog facts come ONLY from
    /// the actual retained BankProduct during admission, never a replacement map.
    pub fn from_original_catalog(
        lod_table: Snapshot,
        presets: BTreeMap<String, Snapshot>,
    ) -> Result<Self> {
        let mut s = Self::new(lod_table, presets)?;
        s.policy = ResolutionPolicy::OriginalProductCatalog;
        Ok(s)
    }
    /// Direct or exactly two authenticated original prefab nodes. No generic
    /// hierarchy/variation semantics or live LOD-selection policy is inferred.
    pub fn from_original_catalog_prefabs(
        lod_table: Snapshot,
        presets: BTreeMap<String, Snapshot>,
    ) -> Result<Self> {
        let mut s = Self::new(lod_table, presets)?;
        s.policy = ResolutionPolicy::OriginalProductCatalogPrefabs;
        Ok(s)
    }
    pub(crate) fn with_exact_case_aliases(
        lod_table: Snapshot,
        presets: BTreeMap<String, Snapshot>,
    ) -> Result<Self> {
        let mut s = Self::from_original_catalog_prefabs(lod_table, presets)?;
        s.policy = ResolutionPolicy::ExactCaseAliases;
        Ok(s)
    }
}

/// Descriptive original mapping proof, never a live LOD-selection policy.
#[derive(Clone, Debug)]
pub struct Lod0Proof {
    pub table_sha256: [u8; 32],
    pub group_offset: u32,
    pub view_offset: u32,
    pub source_key: u32,
    pub available_mask: u8,
}
fn u32_at(b: &[u8], at: usize) -> Result<u32> {
    let end = at.checked_add(4).ok_or(Error::Invalid("LOD range"))?;
    Ok(u32::from_le_bytes(
        b.get(at..end)
            .ok_or(Error::Invalid("LOD range"))?
            .try_into()
            .unwrap(),
    ))
}
fn lookup_declaration(raw: &str, policy: ResolutionPolicy) -> Result<&str> {
    // Exact aliases in authenticated ExactCaseAliases and original preset components.
    // This is NOT a general case normalizer; original components stay unchanged.
    let lookup = if matches!(policy, ResolutionPolicy::ExactCaseAliases) {
        match raw {
            "data/hd/env/preset/act1/outdoors/Uriver/terrain.model" => {
                "data/hd/env/preset/act1/outdoors/uriver/terrain.model"
            }
            "data/hd/env/preset/act1/outdoors/LriverC/terrain.model" => {
                "data/hd/env/preset/act1/outdoors/lriverc/terrain.model"
            }
            _ => raw,
        }
    } else {
        raw
    };
    canonical(lookup)?;
    Ok(lookup)
}

fn lod0(
    table: &Snapshot,
    declared: &str,
    physical: &str,
    model_sha: [u8; 32],
    policy: ResolutionPolicy,
) -> Result<Lod0Proof> {
    let declared = lookup_declaration(declared, policy)?;
    canonical(physical)?;
    match policy {
        ResolutionPolicy::FixedTwo => {
            let p = PROFILES
                .iter()
                .find(|p| p.0 == declared)
                .ok_or(Error::Invalid("unsupported original LOD declaration"))?;
            need(
                physical == p.1 && model_sha == parse_sha(p.2)?,
                "declared model to physical LOD0 association",
            )?;
        }
        ResolutionPolicy::OriginalProductCatalog
        | ResolutionPolicy::OriginalProductCatalogPrefabs
        | ResolutionPolicy::ExactCaseAliases => {
            need(
                declared.ends_with(".model") && !declared.contains("_lod"),
                "unsupported pre-resolved or non-model declaration",
            )?;
        }
    }
    let b = table.bytes();
    need(
        table.sha256() == parse_sha(ORIGINAL_LOD_TABLE_SHA)?,
        "original LOD table version",
    )?;
    let gc = u32_at(b, 0)? as usize;
    let vc = u32_at(b, 8)? as usize;
    let pc = u32_at(b, 16)? as usize;
    let gs = 4 + u32_at(b, 4)? as usize;
    let vs = 12 + u32_at(b, 12)? as usize;
    let ps = 20 + u32_at(b, 20)? as usize;
    need(
        gs == 24 && gs + 44 * gc == vs && vs + 12 * vc == ps && ps + 32 * pc == b.len(),
        "original LOD partitions",
    )?;
    let key = declared.bytes().fold(0x811c9dc5u32, |h, c| {
        (h ^ u32::from(c)).wrapping_mul(0x1000193)
    });
    let matches = (0..gc)
        .filter(|i| u32_at(b, gs + 44 * i).ok() == Some(key))
        .collect::<Vec<_>>();
    need(matches.len() == 1, "unique original LOD group")?;
    let at = gs + 44 * matches[0];
    let mask = b[at + 28];
    need(mask & 2 != 0, "original LOD0 unavailable")?;
    // Explicit LOD0 is the first declared view; higher LOD policy is not inferred.
    let view = (at as i64) + 36 + (u32_at(b, at + 36)? as i32 as i64);
    need(
        view >= vs as i64 && view + 12 <= ps as i64 && (view - vs as i64) % 12 == 0,
        "original LOD view",
    )?;
    let view = view as usize;
    let n = u32_at(b, view + 4)? as usize;
    let part = (view as i64) + 8 + (u32_at(b, view + 8)? as i32 as i64);
    need(
        n > 0
            && part >= ps as i64
            && (part - ps as i64) % 32 == 0
            && part + (n as i64) * 32 <= b.len() as i64,
        "original LOD parts",
    )?;
    if !matches!(policy, ResolutionPolicy::FixedTwo) {
        // Proved original normalizer formatting, gated by actual table resolution.
        // This is explicit requested LOD0, not absent-key fallback or live defaults.
        let resolved = format!("{}_lod0.model", &declared[..declared.len() - 6]);
        need(
            physical == resolved,
            "declared model to physical LOD0 association",
        )?;
    }
    Ok(Lod0Proof {
        table_sha256: table.sha256(),
        group_offset: at as u32,
        view_offset: view as u32,
        source_key: key,
        available_mask: mask,
    })
}

/// Sealed join; returned JSON remains descriptive source facts, not render defaults.
pub struct SourceDrawIdentity {
    stable_entity: [u8; 32],
    stable_draw: [u8; 32],
    assembly_sha: [u8; 32],
    request: DrawRequest,
    preset_sha: [u8; 32],
    original_entity: Value,
    placement: Value,
    model: Value,
    chain: Value,
    original_nodes: Value,
    material_records: Value,
    physical_model: String,
    model_sha: [u8; 32],
    lod: Lod0Proof,
}
impl SourceDrawIdentity {
    pub fn stable_entity(&self) -> [u8; 32] {
        self.stable_entity
    }
    pub fn stable_draw(&self) -> [u8; 32] {
        self.stable_draw
    }
    pub fn assembly_sha256(&self) -> [u8; 32] {
        self.assembly_sha
    }
    pub fn request(&self) -> &DrawRequest {
        &self.request
    }
    pub fn preset_sha256(&self) -> [u8; 32] {
        self.preset_sha
    }
    pub fn original_entity(&self) -> &Value {
        &self.original_entity
    }
    pub fn placement(&self) -> &Value {
        &self.placement
    }
    pub fn model_component(&self) -> &Value {
        &self.model
    }
    pub fn transform_chain(&self) -> &Value {
        &self.chain
    }
    /// Authenticated original node/edge records, distinct from authored placement.
    pub fn original_nodes(&self) -> &Value {
        &self.original_nodes
    }
    pub fn material_records(&self) -> &Value {
        &self.material_records
    }
    pub fn physical_model(&self) -> &str {
        &self.physical_model
    }
    pub fn model_sha256(&self) -> [u8; 32] {
        self.model_sha
    }
    pub fn lod0(&self) -> &Lod0Proof {
        &self.lod
    }
}

fn component<'a>(entity: &'a Value, kind: &str) -> Result<(usize, &'a Value)> {
    let v = array(entity, "components")?
        .iter()
        .enumerate()
        .filter(|(_, v)| v.get("type").and_then(Value::as_str) == Some(kind))
        .collect::<Vec<_>>();
    need(v.len() == 1, "unique original source component")?;
    Ok(v[0])
}

fn placement_identity(placement: &Value, policy: ResolutionPolicy) -> Result<()> {
    let pair = |key| -> Result<()> {
        let v = array(placement, key)?;
        need(
            v.len() == 2 && v.iter().all(|v| v.as_i64().is_some()),
            "piece integer pair identity",
        )
    };
    match text(placement, "kind")? {
        "preset" => pair("cell"),
        "cluster" if !matches!(policy, ResolutionPolicy::FixedTwo) => {
            // Retained assembly's authored placement provenance, not native
            // scatter/seed/biome recovery. Do not manufacture a preset cell.
            pair("room")?;
            pair("tile")?;
            need(
                field(placement, "group")?.as_u64().is_some()
                    && field(placement, "offset")?.as_u64().is_some(),
                "cluster group/offset identity",
            )?;
            let source = text(placement, "source")?;
            canonical(source)?;
            need(
                source.starts_with("data/global/tiles/") && source.ends_with(".ds1"),
                "cluster tile source identity",
            )
        }
        _ => Err(Error::Invalid("unsupported source placement kind")),
    }
}

#[cfg(test)]
mod placement_tests {
    use super::*;
    #[test]
    fn authored_cluster_identity_is_explicit_and_complete() {
        let p = json!({"kind":"cluster","room":[1312,1040],"tile":[1,1],"group":23,"offset":0,
            "source":"data/global/tiles/act1/outdoors/stone.ds1"});
        assert!(placement_identity(&p, ResolutionPolicy::OriginalProductCatalog).is_ok());
        assert!(placement_identity(&p, ResolutionPolicy::FixedTwo).is_err());
        for key in ["room", "tile", "group", "offset", "source"] {
            let mut changed = p.clone();
            changed.as_object_mut().unwrap().remove(key);
            assert!(
                placement_identity(&changed, ResolutionPolicy::OriginalProductCatalog).is_err()
            );
        }
        for (key, value) in [
            ("room", json!([1.5, 2])),
            ("tile", json!([1])),
            ("group", json!(-1)),
            ("offset", json!(null)),
            ("source", json!("stone.ds1")),
            ("kind", json!("unknown")),
        ] {
            let mut changed = p.clone();
            changed[key] = value;
            assert!(
                placement_identity(&changed, ResolutionPolicy::OriginalProductCatalog).is_err()
            );
        }
        let preset = json!({"kind":"preset","cell":[37,3]});
        assert!(placement_identity(&preset, ResolutionPolicy::FixedTwo).is_ok());
        assert!(placement_identity(&preset, ResolutionPolicy::OriginalProductCatalog).is_ok());
    }
}
fn prefab_parent(assembly: &Value, chain: &[Value], sources: &JoinSources) -> Result<Value> {
    need(chain.len() == 2, "unsupported prefab chain depth")?;
    let parent = &chain[0];
    let child = &chain[1];
    let name = text(parent, "source")?;
    let child_name = text(child, "source")?;
    canonical(name)?;
    canonical(child_name)?;
    need(name != child_name, "cyclic prefab source")?;
    let source = sources
        .presets
        .get(name)
        .ok_or(Error::Invalid("missing requested original parent"))?;
    need(
        parse_sha(text(field(field(assembly, "sources")?, name)?, "sha256")?)? == source.sha256(),
        "original parent source hash",
    )?;
    let doc = encoded::parse_json(source.bytes())?;
    let id = field(parent, "id")?
        .as_u64()
        .filter(|v| *v <= u32::MAX as u64)
        .ok_or(Error::Invalid("parent entity id"))?;
    let found = array(&doc, "entities")?
        .iter()
        .filter(|e| e.get("id").and_then(Value::as_u64) == Some(id))
        .collect::<Vec<_>>();
    need(found.len() == 1, "unique original parent entity")?;
    let entity = found[0];
    need(
        text(entity, "name")? == text(parent, "entity")?,
        "original parent name",
    )?;
    let (ti, transform) = component(entity, "TransformDefinitionComponent")?;
    need(
        transform == field(parent, "transform")?,
        "exact original parent transform",
    )?;
    need(
        transform
            .get("inheritOnlyPosition")
            .and_then(Value::as_bool)
            == Some(false),
        "unsupported prefab inheritance",
    )?;
    let edges = array(entity, "components")?
        .iter()
        .enumerate()
        .filter(|(_, c)| {
            c.get("type").and_then(Value::as_str) == Some("PrefabPlacementDefinitionComponent")
                && c.get("prefab").and_then(Value::as_str) == Some(child_name)
        })
        .collect::<Vec<_>>();
    need(edges.len() == 1, "unique exact original prefab edge")?;
    let (edge_index, edge) = edges[0];
    text(edge, "name")?;
    Ok(
        json!({"source":name,"sha256":source.sha256(),"entity":entity,
        "transformComponentIndex":ti,"prefabComponentIndex":edge_index,"prefabComponent":edge}),
    )
}

#[cfg(test)]
mod prefab_tests {
    use super::*;
    use d2r_assets::source::AssetBytes;
    fn snap(v: &Value) -> Snapshot {
        let bytes = serde_json::to_vec(v).unwrap();
        let a = AssetBytes::new("explicit prefab CPU adversary", bytes);
        Snapshot::admit(&a, a.bytes().len() as u64, a.sha256()).unwrap()
    }
    #[test]
    #[ignore = "requires D2R_MAP_WORKSPACE; retained original parent evidence, no native/GPU"]
    fn actual_original_prefab_edge_negatives() {
        let root = std::path::PathBuf::from(std::env::var_os("D2R_MAP_WORKSPACE").unwrap());
        let input: Value = serde_json::from_slice(
            &std::fs::read(
                root.join("artifacts/rust-migration192/map/slice05/oracle01/input.json"),
            )
            .unwrap(),
        )
        .unwrap();
        let raw = std::fs::read(input["assembly"]["path"].as_str().unwrap()).unwrap();
        let actual = AssetBytes::new("actual region5 assembly", raw);
        assert_eq!(
            actual.sha256(),
            parse_sha(input["assembly"]["sha256"].as_str().unwrap()).unwrap()
        );
        let assembly: Value = serde_json::from_slice(actual.bytes()).unwrap();
        let chain = assembly["placements"][7581]["transformChain"]
            .as_array()
            .unwrap()
            .clone();
        let name = chain[0]["source"].as_str().unwrap();
        let record = &assembly["sources"][name];
        let raw = std::fs::read(record["path"].as_str().unwrap()).unwrap();
        let actual = AssetBytes::new("actual denent2 original", raw);
        let original = Snapshot::admit(
            &actual,
            actual.bytes().len() as u64,
            parse_sha(record["sha256"].as_str().unwrap()).unwrap(),
        )
        .unwrap();
        let original_doc: Value = serde_json::from_slice(original.bytes()).unwrap();
        // Parent-only validator needs no table/model bytes: no scene or authority
        // can be minted through it. Full admission is tested by the public API.
        let mut sources = JoinSources {
            lod_table: original.clone(),
            presets: BTreeMap::from([(name.into(), original.clone())]),
            policy: ResolutionPolicy::OriginalProductCatalogPrefabs,
        };
        assert!(prefab_parent(&assembly, &chain, &sources).is_ok());
        let mut n = 0;
        for kind in [
            "missing",
            "hash",
            "cycle",
            "depth",
            "reverse",
            "parent-transform",
            "wrong-child",
            "duplicate-id",
            "ambiguous-edge",
            "unlinked",
            "inheritance",
            "missing-edge-name",
        ] {
            let mut a = assembly.clone();
            let mut c = chain.clone();
            let mut doc = original_doc.clone();
            let entity_index = doc["entities"]
                .as_array()
                .unwrap()
                .iter()
                .position(|e| e["id"] == chain[0]["id"])
                .unwrap();
            match kind {
                "missing" => {
                    sources.presets.clear();
                }
                "hash" => {
                    a["sources"][name]["sha256"] = json!("00".repeat(32));
                }
                "cycle" => {
                    c[1]["source"] = c[0]["source"].clone();
                }
                "depth" => {
                    c.push(c[1].clone());
                }
                "reverse" => {
                    c.reverse();
                }
                "parent-transform" => {
                    c[0]["transform"]["position"]["x"] = json!(999.0);
                }
                "wrong-child" => {
                    c[1]["source"] = json!(
                        "data/hd/env/model/global/prop/act1/outdoors/prefab/stone_clusters/pf_stone10.json"
                    );
                }
                "duplicate-id" => {
                    let e = doc["entities"][entity_index].clone();
                    doc["entities"].as_array_mut().unwrap().push(e);
                }
                "ambiguous-edge" => {
                    let e = doc["entities"][entity_index]["components"][1].clone();
                    doc["entities"][entity_index]["components"]
                        .as_array_mut()
                        .unwrap()
                        .push(e);
                }
                "unlinked" => {
                    doc["entities"][entity_index]["components"][1]["prefab"] =
                        json!("data/hd/unrelated.json");
                }
                "inheritance" => {
                    doc["entities"][entity_index]["components"][0]["inheritOnlyPosition"] =
                        json!(true);
                    c[0]["transform"]["inheritOnlyPosition"] = json!(true);
                }
                "missing-edge-name" => {
                    doc["entities"][entity_index]["components"][1]
                        .as_object_mut()
                        .unwrap()
                        .remove("name");
                }
                _ => unreachable!(),
            }
            if doc != original_doc {
                // Explicit adversarial document and matching hash test the edge
                // logic, not merely failure of the outer original-hash check.
                let changed = snap(&doc);
                a["sources"][name]["sha256"] = json!(
                    changed
                        .sha256()
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect::<String>()
                );
                sources.presets.insert(name.into(), changed);
            }
            assert!(prefab_parent(&a, &c, &sources).is_err(), "{kind}");
            n += 1;
            println!("PASS original prefab edge negative {kind}");
            sources.presets.insert(name.into(), original.clone());
        }
        println!("PREFAB_EDGE_NEGATIVES={n}");
    }
}
/// Shared source-only chain association. Placement identity is supplied by each
/// named cohort separately; this does not create a scene/current draw permit.
pub(crate) struct OriginalChainJoin {
    pub parent: Option<Value>,
    pub source: String,
    pub preset_sha: [u8; 32],
    pub entity: Value,
    pub model: Value,
    pub model_index: usize,
    pub transform_index: usize,
    pub lod: Lod0Proof,
}
pub(crate) fn original_chain_join(
    assembly: &Value,
    row: &Value,
    expected_entity: &str,
    expected_physical: &str,
    model_sha: [u8; 32],
    sources: &JoinSources,
) -> Result<OriginalChainJoin> {
    let chain = array(row, "transformChain")?;
    let parent = if chain.len() == 1 {
        None
    } else {
        need(
            matches!(
                sources.policy,
                ResolutionPolicy::OriginalProductCatalogPrefabs | ResolutionPolicy::ExactCaseAliases
            ),
            "nested scene chain not yet supported",
        )?;
        Some(prefab_parent(assembly, chain, sources)?)
    };
    let link = chain.last().ok_or(Error::Invalid("empty scene chain"))?;
    let name = text(link, "source")?;
    canonical(name)?;
    let preset = sources
        .presets
        .get(name)
        .ok_or(Error::Invalid("missing requested original preset"))?;
    let source_record = field(field(assembly, "sources")?, name)?;
    need(
        parse_sha(text(source_record, "sha256")?)? == preset.sha256(),
        "original preset source hash",
    )?;
    let original = encoded::parse_json(preset.bytes())?;
    let id = field(link, "id")?
        .as_u64()
        .filter(|v| *v <= u32::MAX as u64)
        .ok_or(Error::Invalid("source entity id"))?;
    let matched = array(&original, "entities")?
        .iter()
        .filter(|v| v.get("id").and_then(Value::as_u64) == Some(id))
        .collect::<Vec<_>>();
    need(matched.len() == 1, "unique original source entity")?;
    let entity = matched[0];
    need(
        text(entity, "name")? == text(link, "entity")? && text(entity, "name")? == expected_entity,
        "source entity name",
    )?;
    let (model_index, model) = component(entity, "ModelDefinitionComponent")?;
    let (transform_index, transform) = component(entity, "TransformDefinitionComponent")?;
    need(
        model == field(row, "model")? && transform == field(link, "transform")?,
        "exact original component join",
    )?;
    if parent.is_some() {
        need(
            transform
                .get("inheritOnlyPosition")
                .and_then(Value::as_bool)
                == Some(false),
            "unsupported prefab inheritance",
        )?;
    }
    let physical = text(row, "resolvedModel")?;
    need(
        physical == expected_physical,
        "selected physical model changed",
    )?;
    let lod = lod0(
        &sources.lod_table,
        text(model, "filename")?,
        physical,
        model_sha,
        sources.policy,
    )?;
    Ok(OriginalChainJoin {
        parent,
        source: name.into(),
        preset_sha: preset.sha256(),
        entity: entity.clone(),
        model: model.clone(),
        model_index,
        transform_index,
        lod,
    })
}

fn join(
    assembly: &Value,
    row: &Value,
    request: &DrawRequest,
    draw: &crate::bank::BankDraw,
    sources: &JoinSources,
    assembly_sha: [u8; 32],
    material_records: Value,
) -> Result<SourceDrawIdentity> {
    let chain = array(row, "transformChain")?;
    let model_sha = draw.geometry().source_sha256();
    let joined = original_chain_join(
        assembly,
        row,
        &draw.entity,
        &draw.source,
        model_sha,
        sources,
    )?;
    let parent = joined.parent;
    let name = joined.source.as_str();
    let preset_sha = joined.preset_sha;
    let entity = &joined.entity;
    let model = &joined.model;
    let model_index = joined.model_index;
    let transform_index = joined.transform_index;
    let id = field(entity, "id")?
        .as_u64()
        .ok_or(Error::Invalid("source entity id"))?;
    let physical = text(row, "resolvedModel")?;
    let lod = joined.lod;
    let placement = field(row, "placement")?;
    placement_identity(placement, sources.policy)?;
    let offset = array(row, "offsetWorld")?;
    need(
        offset.len() == 3
            && offset
                .iter()
                .all(|v| v.as_f64().is_some_and(f64::is_finite)),
        "piece offset identity",
    )?;
    let origin = array(assembly, "originTile")?;
    need(
        origin.len() == 2 && origin.iter().all(|v| v.as_i64().is_some()),
        "source frame origin",
    )?;
    // Deliberately exclude assembly revision, placement index and original byte hash
    // from stable identity. Retained piece/component identity survives reindexing;
    // changed content is represented by the separately retained provenance hashes.
    let direct_identity = json!({"schema":"bank-scene-entity24/v1","origin":origin,
        "placement":placement,"offsetWorld":offset,"source":name,"entity":id,
        "component":model_index,"componentName":text(model,"name")?});
    let stable_entity = if let Some(p) = &parent {
        digest(
            &json!({"schema":"bank-scene-prefab-entity24/v1","leaf":direct_identity,
            "parent":{"source":p["source"],"entity":p["entity"]["id"],"entityName":p["entity"]["name"],
                "transformComponentIndex":p["transformComponentIndex"],"prefabComponentIndex":p["prefabComponentIndex"],
                "prefabComponentName":p["prefabComponent"]["name"],"prefab":p["prefabComponent"]["prefab"]}}),
        )?
    } else {
        digest(&direct_identity)?
    };
    let mut original_nodes = Vec::new();
    if let Some(p) = parent {
        original_nodes.push(p);
    }
    original_nodes.push(json!({"source":name,"sha256":preset_sha,"entity":entity,
        "transformComponentIndex":transform_index,"modelComponentIndex":model_index}));
    let stable_draw = digest(
        &json!({"entity":stable_entity,"part":request.part,"group":draw.geometry().topology_group()}),
    )?;
    Ok(SourceDrawIdentity {
        stable_entity,
        stable_draw,
        assembly_sha,
        request: request.clone(),
        preset_sha: preset_sha,
        original_entity: entity.clone(),
        placement: placement.clone(),
        model: model.clone(),
        chain: Value::Array(chain.clone()),
        original_nodes: Value::Array(original_nodes),
        material_records,
        physical_model: physical.into(),
        model_sha,
        lod,
    })
}

struct Scene {
    product: Arc<BankProduct>,
    source: SourceCapability,
    ticket: Ticket,
    joins: Vec<(usize, SourceDrawIdentity)>,
    _sources: JoinSources,
}
#[derive(Clone)]
pub struct BankSceneSource {
    inner: Arc<Scene>,
}
impl BankSceneSource {
    /// Complete-or-error for the explicitly requested subset. No implicit skips.
    pub fn admit(
        product: Arc<BankProduct>,
        sources: JoinSources,
        requested: Vec<DrawRequest>,
        expected_source: &SourceCapability,
        expected_ticket: &Ticket,
    ) -> Result<Self> {
        need(
            !requested.is_empty() && requested.len() <= 20_000,
            "scene request count",
        )?;
        let unique = requested.iter().collect::<BTreeSet<_>>();
        need(unique.len() == requested.len(), "duplicate scene request")?;
        let (input, source, ticket) = product.scene_context()?;
        need(
            source.same_owner(expected_source),
            "foreign scene source epoch",
        )?;
        source.check_ticket(expected_ticket)?;
        need(
            ticket.key() == expected_ticket.key() && ticket.content() == expected_ticket.content(),
            "exact scene bank ticket",
        )?;
        let assembly = encoded::parse_json(input.assembly.bytes())?;
        let places = array(&assembly, "placements")?;
        let draws = product.draws()?;
        let mut joins = Vec::new();
        let mut ids = BTreeSet::new();
        for request in requested {
            product.check()?;
            let row = places
                .get(request.placement_index as usize)
                .ok_or(Error::Invalid(
                    "requested placement missing or room unsupported",
                ))?;
            let candidates = draws
                .iter()
                .enumerate()
                .filter(|(_, d)| d.instance == request.placement_index && d.part == request.part)
                .collect::<Vec<_>>();
            need(
                candidates.len() == 1,
                "requested bank draw missing, excluded or ambiguous",
            )?;
            let (index, draw) = candidates[0];
            let (_, audit) = product.scene_records(draw.instance, &draw.part)?;
            // The product already checks this source model against the retained
            // catalog during preparation. Rebind it explicitly at this new boundary.
            let original_model = product.scene_original_model(&draw.source)?;
            need(
                original_model.sha256() == draw.geometry().source_sha256()
                    && original_model.sha256() == parse_sha(text(audit, "sourceSHA256")?)?,
                "scene model/catalog/geometry source hash association",
            )?;
            let records = array(audit, "materials")?
                .iter()
                .filter(|m| m.get("mesh").and_then(Value::as_str) == Some(draw.part.as_str()))
                .cloned()
                .collect::<Vec<_>>();
            need(!records.is_empty(), "source material records")?;
            let identity = join(
                &assembly,
                row,
                &request,
                draw,
                &sources,
                input.assembly.sha256(),
                Value::Array(records),
            )?;
            need(
                ids.insert(identity.stable_draw),
                "duplicate piece-qualified draw identity",
            )?;
            joins.push((index, identity));
        }
        product.check()?;
        source.check_ticket(expected_ticket)?;
        Ok(Self {
            inner: Arc::new(Scene {
                product,
                source,
                ticket,
                joins,
                _sources: sources,
            }),
        })
    }
    pub fn check(&self) -> Result<()> {
        self.inner.source.check_ticket(&self.inner.ticket)?;
        self.inner.product.check()
    }
    pub fn source(&self) -> Result<SourceCapability> {
        self.check()?;
        Ok(self.inner.source.clone())
    }
    pub fn ticket(&self) -> Result<Ticket> {
        self.check()?;
        Ok(self.inner.ticket.clone())
    }
    pub fn pin(&self) -> Result<Pin> {
        self.check()?;
        self.inner.product.pin()
    }
    /// Count/identity metadata is descriptive, not a future render permit.
    pub fn len(&self) -> usize {
        self.inner.joins.len()
    }
    pub fn is_empty(&self) -> bool {
        self.inner.joins.is_empty()
    }
    pub fn draw(&self, index: usize) -> Result<DrawView> {
        self.check()?;
        need(index < self.len(), "scene draw index")?;
        Ok(DrawView {
            scene: self.clone(),
            index,
        })
    }
    pub fn missing_render_requirements(&self) -> &'static [&'static str] {
        &[
            "selected source shader variant",
            "complete original material/global banks",
            "current cache/light/frame producers",
            "GPU allocation/submission owner",
            "world publication",
        ]
    }
    /// Descriptive named resolution mode; not render readiness or current authority.
    pub fn resolution_profile(&self) -> &'static str {
        self.inner._sources.policy.name()
    }
}
#[derive(Clone)]
pub struct DrawView {
    scene: BankSceneSource,
    index: usize,
}
impl DrawView {
    fn original(&self) -> Result<&crate::bank::BankDraw> {
        self.scene.check()?;
        Ok(&self.scene.inner.product.draws()?[self.scene.inner.joins[self.index].0])
    }
    pub fn identity(&self) -> Result<&SourceDrawIdentity> {
        self.scene.check()?;
        Ok(&self.scene.inner.joins[self.index].1)
    }
    pub fn geometry(&self) -> Result<GeometryView> {
        Ok(self.original()?.geometry().clone())
    }
    pub fn materials(&self) -> Result<&[MaterialBinding]> {
        Ok(self.original()?.materials())
    }
    pub fn world(&self) -> Result<[[f64; 4]; 4]> {
        Ok(self.original()?.world)
    }
    pub fn normal(&self) -> Result<[[f64; 3]; 3]> {
        Ok(self.original()?.normal)
    }
    pub fn determinant_sign(&self) -> Result<f32> {
        Ok(self.original()?.determinant_sign)
    }
    pub fn pin(&self) -> Result<Pin> {
        self.scene.pin()
    }
}

#[cfg(test)]
mod exact_case_alias_tests {
    use super::*;
    #[test]
    fn only_named_profile_admits_exact_original_case_aliases() {
        for (raw, canonical_name) in [
            (
                "data/hd/env/preset/act1/outdoors/Uriver/terrain.model",
                "data/hd/env/preset/act1/outdoors/uriver/terrain.model",
            ),
            (
                "data/hd/env/preset/act1/outdoors/LriverC/terrain.model",
                "data/hd/env/preset/act1/outdoors/lriverc/terrain.model",
            ),
        ] {
            let original = raw.as_bytes().to_vec();
            assert_eq!(
                lookup_declaration(raw, ResolutionPolicy::ExactCaseAliases).unwrap(),
                canonical_name
            );
            assert_eq!(raw.as_bytes(), original);
            for policy in [
                ResolutionPolicy::FixedTwo,
                ResolutionPolicy::OriginalProductCatalog,
                ResolutionPolicy::OriginalProductCatalogPrefabs,
            ] {
                assert!(lookup_declaration(raw, policy).is_err());
            }
        }
        for wrong in [
            "data/hd/env/preset/act1/outdoors/URIVER/terrain.model",
            "data/hd/env/preset/act1/outdoors/Lriverc/terrain.model",
            "data/hd/env/preset/act1/outdoors/Uriver/Terrain.model",
        ] {
            assert!(lookup_declaration(wrong, ResolutionPolicy::ExactCaseAliases).is_err());
        }
    }
}
