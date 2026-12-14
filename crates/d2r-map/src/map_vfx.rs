//! Map-placed original VFX (`VfxDefinitionComponent`) placements of a source
//! assembly, owned by the same streamed windows as the model placements.
//!
//! Composition is the d2r-map `bank` rule unchanged: the product of the
//! reversed transform chain (row-vector convention, `terrain::transform`), plus
//! `offsetWorld`, plus the selected-window anchor for `preset` placements.
//! Window ownership is `floor(offsetWorld / 160) * 16` per axis, exactly the
//! bank `in_window` rule, so an effect streams with the models of its preset.
//!
//! This module decodes placement data only. It does not confer source
//! authority, readiness, GPU residency or a native spawn/visibility policy.
use crate::terrain::{self, Mat};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("map vfx: {0}")]
    Invalid(String),
    #[error("map vfx transform: {0}")]
    Transform(#[from] terrain::Error),
}
pub type Result<T> = std::result::Result<T, Error>;
fn bad(s: impl Into<String>) -> Error {
    Error::Invalid(s.into())
}

/// Window key `(x, z)` in the streaming manifest naming (`"224-16"`).
pub type WindowKey = (i32, i32);
pub fn window_name(key: WindowKey) -> String {
    format!("{}-{}", key.0, key.1)
}
pub fn parse_window(name: &str) -> Result<WindowKey> {
    // Split at the first '-' after position 0 so negative X keys ("-16--32", 908) parse.
    let at = name.char_indices().skip(1).find(|&(_, c)| c == '-').map(|(i, _)| i).ok_or_else(|| bad("window name"))?;
    let (x, z) = (&name[..at], &name[at + 1..]);
    Ok((x.parse().map_err(|_| bad("window x"))?, z.parse().map_err(|_| bad("window z"))?))
}
/// bank.rs `in_window`: the window that owns a placement with this offset.
pub fn owner_window(offset_world: [f64; 3]) -> WindowKey {
    (((offset_world[0] / 160.).floor() * 16.) as i32, ((offset_world[2] / 160.).floor() * 16.) as i32)
}

/// One original map-placed effect instance.
#[derive(Clone, Debug, PartialEq)]
pub struct VfxPlacement {
    pub window: WindowKey,
    /// Source entity name and id inside its preset definition.
    pub entity: String,
    pub id: u64,
    /// Preset definition that declares the entity.
    pub source: String,
    /// Original `VfxDefinitionComponent.filename` (case as authored).
    pub filename: String,
    pub hard_kill_on_destroy: bool,
    /// Composed effect-to-world matrix, row-vector convention (row 3 = translation).
    pub world: Mat,
}
impl VfxPlacement {
    pub fn position(&self) -> [f64; 3] {
        [self.world[3][0], self.world[3][1], self.world[3][2]]
    }
    /// Lower-cased resource key used to share one immutable effect per file.
    pub fn effect_key(&self) -> String {
        self.filename.to_ascii_lowercase()
    }
}

fn number(v: &Value, what: &str) -> Result<f64> {
    v.as_f64().filter(|x| x.is_finite()).ok_or_else(|| bad(format!("{what} not a finite number")))
}

/// Decode every `VfxDefinitionComponent` entity of an assembly (`entities`
/// rows written by `assemble_region.py`). `anchor` is the selected-window
/// anchor (`anchor-proof.json` `anchor[..3]`) that `bank.rs` adds to preset
/// placements.
pub fn decode_assembly(assembly: &Value, anchor: [f64; 3]) -> Result<Vec<VfxPlacement>> {
    let entities = assembly["entities"].as_array().ok_or_else(|| bad("assembly entities"))?;
    if entities.len() > 1_000_000 {
        return Err(bad("entity count"));
    }
    let mut out = Vec::new();
    for e in entities {
        let components = e["components"].as_array().ok_or_else(|| bad("entity components"))?;
        for c in components.iter().filter(|c| c["type"] == "VfxDefinitionComponent") {
            let filename = c["filename"].as_str().ok_or_else(|| bad("vfx filename"))?;
            if filename.is_empty() || !filename.to_ascii_lowercase().ends_with(".particles") {
                return Err(bad("vfx filename is not an original .particles container"));
            }
            let chain = e["transformChain"].as_array().ok_or_else(|| bad("transform chain"))?;
            if chain.is_empty() || chain.len() > 128 {
                return Err(bad("transform chain length"));
            }
            let mut world = terrain::chain_world(&chain[..])?;
            let off = e["offsetWorld"].as_array().filter(|a| a.len() == 3).ok_or_else(|| bad("offsetWorld"))?;
            let offset = [number(&off[0], "offset")?, number(&off[1], "offset")?, number(&off[2], "offset")?];
            for i in 0..3 {
                world[3][i] += offset[i];
            }
            let kind = &e["placement"]["kind"];
            if !(kind.is_null() || kind.is_string()) {
                return Err(bad("placement kind"));
            }
            if kind == "preset" {
                for i in 0..3 {
                    world[3][i] += anchor[i];
                }
            }
            if !world.iter().flatten().all(|v| v.is_finite()) {
                return Err(bad("non-finite composed world"));
            }
            out.push(VfxPlacement {
                window: owner_window(offset),
                entity: e["entity"].as_str().unwrap_or_default().to_owned(),
                id: e["id"].as_u64().unwrap_or(0),
                source: e["source"].as_str().unwrap_or_default().to_owned(),
                filename: filename.to_owned(),
                hard_kill_on_destroy: c["hardKillOnDestroy"].as_bool().unwrap_or(false),
                world,
            });
        }
    }
    Ok(out)
}

/// Immutable per-window placement index. Effects are shared by file key; the
/// index only holds placements.
#[derive(Clone, Debug, Default)]
pub struct WindowVfx {
    pub windows: BTreeMap<WindowKey, Vec<VfxPlacement>>,
    pub assembly_sha256: String,
}
impl WindowVfx {
    pub fn build(assembly_bytes: &[u8], anchor: [f64; 3], windows: &[WindowKey]) -> Result<Self> {
        let value: Value = serde_json::from_slice(assembly_bytes).map_err(|e| bad(e.to_string()))?;
        let mut index = Self {
            assembly_sha256: hex(&Sha256::digest(assembly_bytes)),
            ..Default::default()
        };
        for w in windows {
            index.windows.entry(*w).or_default();
        }
        for p in decode_assembly(&value, anchor)? {
            if let Some(rows) = index.windows.get_mut(&p.window) {
                rows.push(p);
            }
        }
        Ok(index)
    }
    pub fn placements(&self, window: WindowKey) -> &[VfxPlacement] {
        self.windows.get(&window).map(Vec::as_slice).unwrap_or(&[])
    }
    pub fn effect_keys(&self) -> std::collections::BTreeSet<String> {
        self.windows.values().flatten().map(VfxPlacement::effect_key).collect()
    }
    pub fn total(&self) -> usize {
        self.windows.values().map(Vec::len).sum()
    }
}
fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn tr(p: [f64; 3], q: [f64; 4]) -> Value {
        json!({"type":"TransformDefinitionComponent","position":{"x":p[0],"y":p[1],"z":p[2]},
               "orientation":{"x":q[0],"y":q[1],"z":q[2],"w":q[3]},"scale":{"x":1.0,"y":1.0,"z":1.0},"inheritOnlyPosition":false})
    }
    fn assembly() -> Value {
        let s = std::f64::consts::FRAC_1_SQRT_2;
        json!({"entities":[
            {"entity":"FX_fog_01","id":7,"source":"bord4.json","offsetWorld":[2560.0,0.0,160.0],"placement":{"kind":"preset"},
             "transformChain":[{"transform":tr([10.0,0.0,0.0],[0.0,s,0.0,s])},{"transform":tr([1.0,0.0,2.0],[0.0,0.0,0.0,1.0])}],
             "components":[{"type":"TransformDefinitionComponent"},{"type":"VfxDefinitionComponent","filename":"data/hd/vfx/particles/env/A.particles","hardKillOnDestroy":false}]},
            {"entity":"model","id":8,"source":"bord4.json","offsetWorld":[0.0,0.0,0.0],"placement":{"kind":"preset"},
             "transformChain":[{"transform":null}],"components":[{"type":"ModelDefinitionComponent"}]},
            {"entity":"FX_sub","id":9,"source":"x.json","offsetWorld":[2399.0,0.0,319.0],"placement":{"kind":"substitution"},
             "transformChain":[{"transform":null}],"components":[{"type":"VfxDefinitionComponent","filename":"data/B.PARTICLES"}]}
        ]})
    }
    #[test]
    fn composition_window_and_anchor_follow_bank_rule() {
        let rows = decode_assembly(&assembly(), [-1.5, 0.0, -2.5]).unwrap();
        assert_eq!(rows.len(), 2);
        // Child (1,0,2) rotated 90deg about Y by the parent then translated by (10,0,0),
        // + offset + anchor (preset only).
        let p = rows[0].position();
        let expect = [10.0 + 2.0 + 2560.0 - 1.5, 0.0, -1.0 + 160.0 - 2.5];
        for i in 0..3 {
            assert!((p[i] - expect[i]).abs() < 1e-9, "{p:?} vs {expect:?}");
        }
        assert_eq!(rows[0].window, (256, 16));
        assert_eq!(rows[1].window, (224, 16));
        assert_eq!(rows[1].position(), [2399.0, 0.0, 319.0]);
        assert_eq!(rows[1].effect_key(), "data/b.particles");
        let index = WindowVfx::build(serde_json::to_vec(&assembly()).unwrap().as_slice(), [0.0; 3], &[(256, 16)]).unwrap();
        assert_eq!(index.total(), 1);
        assert_eq!(index.placements((224, 16)).len(), 0);
    }
    #[test]
    fn refuses_non_particle_and_bad_chains() {
        let mut a = assembly();
        a["entities"][0]["components"][1]["filename"] = json!("data/x.model");
        assert!(decode_assembly(&a, [0.0; 3]).is_err());
        let mut a = assembly();
        a["entities"][0]["transformChain"] = json!([]);
        assert!(decode_assembly(&a, [0.0; 3]).is_err());
        assert_eq!(parse_window("272-32").unwrap(), (272, 32));
        assert_eq!(window_name((224, 16)), "224-16");
    }
    /// Actual streamed Blood Moor region-5 assembly (sha 102bbf4e...) and the
    /// eight traversal windows: 25 original placements (11 mist_30x30,
    /// 11 fog_20x20, 3 FogBase), equal to S/particles887/placements887.py.
    #[test]
    #[ignore = "reads the local region-5 assembly (124 MB); CPU only"]
    fn actual_region5_traversal_windows() {
        let root = &std::env::var("D2R_ROOT").map(std::path::PathBuf::from).unwrap_or_else(|_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."));
        let bytes = std::fs::read(root.join("artifacts/blood-moor-endless151/pipeline17/region-5/assembly.json")).unwrap();
        let anchor: Value = serde_json::from_slice(&std::fs::read(root.join("artifacts/developer-update43/bank45/shore27/anchor-proof.json")).unwrap()).unwrap();
        let a = anchor["anchor"].as_array().unwrap();
        let anchor = [a[0].as_f64().unwrap(), a[1].as_f64().unwrap(), a[2].as_f64().unwrap()];
        let windows: Vec<WindowKey> = ["224-16", "224-32", "240-16", "240-32", "256-16", "256-32", "272-16", "272-32"].iter().map(|w| parse_window(w).unwrap()).collect();
        let index = WindowVfx::build(&bytes, anchor, &windows).unwrap();
        assert_eq!(index.assembly_sha256, "102bbf4e0b26354a60cbac08eb2800404e4d417b2d687fd8cc3648eb8a78f05e");
        assert_eq!(index.total(), 25);
        let counts: Vec<usize> = windows.iter().map(|w| index.placements(*w).len()).collect();
        assert_eq!(counts, [3, 6, 2, 5, 0, 0, 5, 4]);
        let mut per_file = BTreeMap::<String, usize>::new();
        for p in index.windows.values().flatten() {
            *per_file.entry(p.effect_key().rsplit('/').next().unwrap().to_owned()).or_default() += 1;
        }
        assert_eq!(per_file["fx_act1outdoors_mist_30x30.particles"], 11);
        assert_eq!(per_file["fx_act1outdoors_fog_20x20.particles"], 11);
        assert_eq!(per_file["fx_fogbase.particles"], 3);
        let reference: Value = serde_json::from_slice(&std::fs::read(root.join("S/particles887/PLACEMENTS887.private.json")).unwrap()).unwrap();
        let key = |w: WindowKey, p: [f64; 3]| format!("{}:{:.4}:{:.4}:{:.4}", window_name(w), p[0], p[1], p[2]);
        let mut ours: Vec<String> = index.windows.values().flatten().map(|p| key(p.window, p.position())).collect();
        let mut theirs: Vec<String> = reference["placements"].as_array().unwrap().iter().map(|r| key(parse_window(r["window"].as_str().unwrap()).unwrap(), [0, 1, 2].map(|i| r["position"][i].as_f64().unwrap()))).collect();
        ours.sort();
        theirs.sort();
        assert_eq!(ours, theirs);
    }
}
