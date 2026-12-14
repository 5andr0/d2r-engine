//! receives_decals: `DecalDefinitionComponent` entities of a generated piece (preset ground decals).
//!
//! Each assembly entity row with a `DecalDefinitionComponent` becomes one [`PieceDecal`]: its definition
//! component (shared, immutable), the optional `DecalPlatformTierComponent.visibilityTier` raw byte, and its entity
//! world matrix. The world is composed exactly like a piece VFX placement ([`super::piece_vfx`]): the transform chain
//! (`terrain::chain_world`), plus `offsetWorld`, plus the preset anchor for `preset` rows. The renderer feeds
//! these through the original ECS decal pack (`d2r_particles::decal_ecs`).
//!
//! The original definition reader (SOURCE) enumerates the actual
//! definition records and appends one runtime decal per record; the platform tier is a separate component of the
//! same entity (0xFF or missing: the quality byte keeps its constructor value).
//! AUTHORED host rules (as the VFX placements): world composition and the preset anchor, entity order = assembly
//! entity order. UNRESOLVED: the original registry order across pieces and the per-frame candidate producer.
use super::assembled::{AssembledPiece, PtrHashMap, ROW_HAS_DECAL};
use crate::map_vfx::{self, Error, Result, WindowKey};
use serde_json::Value;
use std::sync::Arc;

pub type Mat = [[f64; 4]; 4];

/// One decal entity of a piece.
#[derive(Clone, Debug, PartialEq)]
pub struct PieceDecal {
    pub preset: bool,
    pub window: WindowKey,
    pub entity: String,
    pub id: u64,
    pub source: String,
    /// The `DecalDefinitionComponent` JSON as authored.
    pub definition: Arc<Value>,
    /// `DecalPlatformTierComponent.visibilityTier` raw byte, when the entity has one.
    pub visibility_tier: Option<u8>,
    /// Composed entity-to-world matrix, row-vector convention (row 3 = translation).
    pub world: Mat,
}

fn bad(s: &str) -> Error {
    Error::Invalid(s.into())
}

/// The decal entities of one assembled piece, in assembly entity order.
pub fn piece_decals(assembly: &AssembledPiece, anchor: [f64; 3]) -> Result<Vec<PieceDecal>> {
    struct Row {
        definition: Arc<Value>,
        tier: Option<u8>,
        chain_world: Mat,
        entity: String,
        id: u64,
        source: String,
    }
    let mut rows: PtrHashMap<usize, Option<Row>> = Default::default();
    let mut out = Vec::new();
    for e in &assembly.entities {
        if e.row.flags & ROW_HAS_DECAL == 0 {
            continue;
        }
        let key = Arc::as_ptr(&e.row) as usize;
        let row = match rows.entry(key) {
            std::collections::hash_map::Entry::Occupied(o) => o.into_mut(),
            std::collections::hash_map::Entry::Vacant(v) => {
                let Some(def) = e.row.component("DecalDefinitionComponent") else {
                    v.insert(None);
                    continue;
                };
                let chain = &e.row.chain;
                if chain.is_empty() || chain.len() > 128 {
                    return Err(bad("decal transform chain length"));
                }
                let tier = e.row.component("DecalPlatformTierComponent").and_then(|t| t["visibilityTier"].as_u64()).map(|t| t as u8);
                v.insert(Some(Row {
                    definition: Arc::new(def.clone()),
                    tier,
                    chain_world: crate::terrain::chain_world(&chain[..])?,
                    entity: e.row.entity.as_str().unwrap_or_default().to_owned(),
                    id: e.row.id.as_u64().unwrap_or(0),
                    source: e.row.source.to_string(),
                }))
            }
        };
        let Some(r) = row.as_ref() else { continue };
        let offset = e.offset.f64s().ok_or_else(|| bad("offsetWorld"))?;
        if !offset.iter().all(|x| x.is_finite()) {
            return Err(bad("decal offset not a finite number"));
        }
        let preset = e.placement.value["kind"] == "preset";
        let mut world = r.chain_world;
        for k in 0..3 {
            world[3][k] += offset[k];
        }
        if preset {
            for k in 0..3 {
                world[3][k] += anchor[k];
            }
        }
        if !world.iter().flatten().all(|v| v.is_finite()) {
            return Err(bad("non-finite composed decal world"));
        }
        out.push(PieceDecal {
            preset,
            window: map_vfx::owner_window(offset),
            entity: r.entity.clone(),
            id: r.id,
            source: r.source.clone(),
            definition: r.definition.clone(),
            visibility_tier: r.tier,
            world,
        });
    }
    Ok(out)
}
