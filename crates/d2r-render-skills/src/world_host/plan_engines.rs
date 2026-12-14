//! world / sound: the plan engines of the open world and the biome rule of a window, moved unchanged from
//! `generated` so that renderer modules below the world host (`footprint::layers`) read them. `generated`
//! sets and clears them and re-exports these items.
use d2r_map::generation::hybrid::Cell;
use d2r_map::generation::stream_source::WindowKey;
use d2r_map::generation::window_producer::WindowEngine;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, OnceLock};

/// The runtime engine (play layer collision of a placement plan).
/// world level lifecycle: one engine per open world (the first set wins, as with the earlier OnceLock);
/// `generated::close_plan` forgets it so the host can open the next confirmed level.
pub static ENGINE: std::sync::RwLock<Option<Arc<WindowEngine>>> = std::sync::RwLock::new(None);
pub fn plan_engine() -> Option<Arc<WindowEngine>> {
    ENGINE.read().unwrap_or_else(|p| p.into_inner()).clone()
}

pub static HYBRID_ENGINES: OnceLock<Mutex<HybridEngines>> = OnceLock::new();

pub struct HybridEngines {
    pub active: Arc<WindowEngine>,
    pub overlay: Option<(Arc<WindowEngine>, BTreeSet<Cell>)>,
}

pub fn hybrid_engine(cell: Cell) -> Option<Arc<WindowEngine>> {
    let route = HYBRID_ENGINES.get()?.lock().ok()?;
    Some(route.overlay.as_ref().filter(|(_, cells)| cells.contains(&cell))
        .map_or(&route.active, |(engine, _)| engine).clone())
}

/// The biome stem whose terrain layers window `key`'s composite
/// used. This is the window producer's rule (terrain_packet, `stage_with`): the one biome the window's
/// ring tiles name, a mixed window's primary biome (mixed), else act1_outdoors (room-less rings). None without
/// a runtime producer or for a key that is no window key.
#[cfg_attr(not(feature = "map-audio"), allow(dead_code))]
pub fn window_biome(key: &str) -> Option<String> {
    use d2r_map::generation::window_producer::PieceProvider;
    let k = WindowKey::parse(key).ok()?;
    let engine = hybrid_engine(Cell::for_window(k)).or_else(plan_engine)?;
    let e = &engine;
    let ring = d2r_map::generation::terrain_cache::RING_TILES;
    let pieces = match &e.inputs().pieces {
        PieceProvider::Plan(_) => vec![0],
        PieceProvider::Corridor => {
            let t = d2r_map::generation::world::PIECE_TILES;
            (k.x.div_euclid(t)..=(k.x + ring - 1).div_euclid(t)).collect()
        }
        PieceProvider::Hybrid(_) => e.neighbourhood(e.inputs().window_piece(k)?).ok()?.pieces.iter().map(|p| p.0).collect(),
    };
    let mut stems: std::collections::BTreeMap<String, usize> = Default::default();
    for i in pieces {
        let p = e.piece(i).ok()?;
        for tz in k.z..k.z + ring {
            for tx in k.x..k.x + ring {
                if let Some(b) = p.biomes.get(&[tx, tz]) {
                    *stems.entry(b.to_string()).or_default() += 1;
                }
            }
        }
    }
    // Act IV: a mixed window's composite takes its primary biome (most tiles, ties the first by
    // name) and composites the others per tile (`window_producer` mixed), so its grass, clutter and footsteps
    // follow the primary; act1_outdoors here gave the Pandemonium Fortress Act I clutter. Without mixed
    // (`D2R_MIXED_BIOME=0`): act1_outdoors, as before.
    let act1 = d2r_map::terrain_packet::ACT1_OUTDOORS;
    Some(match stems.len() {
        1 => stems.into_keys().next()?,
        n if n > 1 && d2r_map::generation::window_producer::mixed_biomes_on() => {
            stems.iter().rev().max_by_key(|(_, n)| **n).map(|(s, _)| s.clone())?
        }
        _ => act1.to_owned(),
    })
}
