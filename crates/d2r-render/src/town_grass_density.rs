//! Grass placement density for a ring composited with the installed Harrogath terrain layers.
use super::{bad, Result};
use std::sync::{Arc, OnceLock};

const TOWN: &str = "expansion_town";
const TOWN_PATH: &str = "data/hd/env/biome/expansion_town.json";

// The same CB11 layout as d2r_map::grass::tables. Each layer starts with
// GrassDensity and the three components of GrassDensityVariation.
const FIRST_ROW: usize = 2920;
const ROWS_PER_LAYER: usize = 15;
const ROW_BYTES: usize = 16;

#[derive(Clone)]
pub(super) struct TownDensity(Arc<[[u8; ROW_BYTES]]>);

impl TownDensity {
    pub(super) fn from_biome(bytes: &[u8], detail: u8) -> Result<Self> {
        let biome: serde_json::Value = serde_json::from_slice(
            bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes),
        ).map_err(bad)?;
        let (_, layers) = d2r_quality::terrain::layers(&biome, detail)
            .ok_or_else(|| bad("Harrogath biome is missing terrain layers"))?;
        let layers = d2r_map::captured_inputs::capped_layers(layers);
        let packed = d2r_map::grass::tables(&layers, [0, 0]).map_err(bad)?;
        let count = layers.as_array().ok_or_else(|| bad("Harrogath terrain layer array"))?.len();
        let cb11 = &packed[928 + 400..];
        let mut rows = Vec::with_capacity(count);
        for layer in 0..count {
            let at = (FIRST_ROW + layer * ROWS_PER_LAYER) * ROW_BYTES;
            let source = cb11.get(at..at + ROW_BYTES).ok_or_else(|| bad("grass density source bounds"))?;
            rows.push(source.try_into().map_err(bad)?);
        }
        Ok(Self(rows.into()))
    }

    pub(super) fn write(&self, cb11: &mut [u8]) -> Result<()> {
        for (layer, row) in self.0.iter().enumerate() {
            let at = (FIRST_ROW + layer * ROWS_PER_LAYER) * ROW_BYTES;
            cb11.get_mut(at..at + ROW_BYTES).ok_or_else(|| bad("grass density CB11 bounds"))?
                .copy_from_slice(row);
        }
        Ok(())
    }
}

pub(super) fn for_window(biome: Option<&str>) -> Result<Option<TownDensity>> {
    // Per-window grass gives every window its own biome's full grass rows, atlas and wind (d2r-map
    // `window_grass_on`); this Harrogath-only density patch is the former path.
    if biome != Some(TOWN) || d2r_map::generation::window_packets::window_grass_on() {
        return Ok(None);
    }
    let Some(game) = d2r_assets::gamefiles::active() else { return Ok(None) };
    // GameFiles and Environment Detail are fixed for the process.
    static TOWN_ROWS: OnceLock<TownDensity> = OnceLock::new();
    if let Some(rows) = TOWN_ROWS.get() {
        return Ok(Some(rows.clone()));
    }
    let bytes = game.read(TOWN_PATH).map_err(bad)?;
    let rows = TownDensity::from_biome(&bytes, d2r_map::model_detail::settings().environment_detail)?;
    Ok(Some(TOWN_ROWS.get_or_init(|| rows).clone()))
}

/// Each contributing window encodes its own biome as slot zero. One density
/// table is valid for this frame only when every contributing ring names town.
pub(super) fn frame_rows(all_town: bool, host: Option<&TownDensity>) -> Option<TownDensity> {
    host.filter(|_| all_town).cloned()
}
