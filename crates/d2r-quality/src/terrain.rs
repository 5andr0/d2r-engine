//! Environment Detail outside model LOD (STATIC).
//!
//! - The biome JSON block holding grass and foliage layers: `terrainDataLow`, `Med`, `High`, `Ultra` for
//!   stored values 2..5.
//! - The foliage and clutter material constructors scale the material's AlphaThreshold by 1.0 at High and
//!   VeryHigh (flag `value >= 4`) and by 0.5 below. Only the upper two tiers register the weighted
//!   clutter pass.
//!
//! DATA caveat: lower-tier blocks can hold the same layers under other names (the Chaos biome
//! `act4_diab.json` names them `act4_diab_terrainDataUltra00N_...` in its lower tiers). A lookup by the Ultra
//! layer name does not find them; select layers by position or content, not by name.
use crate::settings::QualitySettings;

pub const BLOCKS: [&str; 4] = ["terrainDataLow", "terrainDataMed", "terrainDataHigh", "terrainDataUltra"];

/// Biome block for an Environment Detail stored value (2..5).
pub fn block(environment_detail: u8) -> &'static str {
    BLOCKS[(environment_detail.clamp(2, 5) - 2) as usize]
}

/// The `terrainLayers` array that an Environment Detail stored value (2..5) selects in a parsed biome JSON,
/// with the block name it came from.
///
/// Callers index layers by position (see the DATA caveat above), so the selected block is used only when it
/// holds as many layers as Ultra. Otherwise, or when the selected block is missing, this falls back to Ultra.
/// DATA: all 58 installed biomes have all four blocks with equal layer counts. Returns `None` when neither
/// block has a layer array.
pub fn layers(biome: &serde_json::Value, environment_detail: u8) -> Option<(&'static str, &serde_json::Value)> {
    let get = |b: &str| biome.get(b)?.get("terrainLayers").filter(|l| l.is_array());
    let ultra = BLOCKS[3];
    let want = block(environment_detail);
    let count = |l: &serde_json::Value| l.as_array().map(Vec::len);
    match (get(want), get(ultra)) {
        (Some(l), Some(u)) if count(l) == count(u) => Some((want, l)),
        (Some(l), None) => Some((want, l)),
        (_, Some(u)) => Some((ultra, u)),
        (None, None) => None,
    }
}

/// [`layers`] for a caller that owns the parsed biome: takes the selected array out of it.
pub fn take_layers(biome: &mut serde_json::Value, environment_detail: u8) -> Option<(&'static str, serde_json::Value)> {
    let name = layers(biome, environment_detail)?.0;
    Some((name, biome[name]["terrainLayers"].take()))
}

/// The quality word ("Low", "Med", "High", "Ultra") of the block that an Environment Detail stored value
/// requests, independent of any biome. Use it in cache keys: Ultra (5) gives "Ultra", as before.
pub fn requested_word(environment_detail: u8) -> &'static str {
    &block(environment_detail)["terrainData".len()..]
}

/// The quality word of the block [`layers`] actually selects in this biome, after the Ultra fallback. Consumers
/// that read several fields of one block (terrain CB4 and texture arrays) take this word for all of them, so
/// they never mix blocks. `None` as in [`layers`].
pub fn selected_word(biome: &serde_json::Value, environment_detail: u8) -> Option<&'static str> {
    layers(biome, environment_detail).map(|(b, _)| &b["terrainData".len()..])
}

/// Scale applied to the foliage / clutter material AlphaThreshold.
pub fn alpha_threshold_scale(settings: &QualitySettings) -> f32 {
    if settings.environment_flag() { 1.0 } else { 0.5 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Row;

    #[test]
    fn tiers() {
        assert_eq!(block(5), "terrainDataUltra");
        assert_eq!(block(2), "terrainDataLow");
        assert_eq!(block(3), "terrainDataMed");
        let mut s = QualitySettings::default();
        assert_eq!(alpha_threshold_scale(&s), 1.0);
        s.set(Row::EnvironmentDetail, 3);
        assert_eq!(alpha_threshold_scale(&s), 0.5);
    }

    #[test]
    fn layers_select_the_block_with_ultra_fallback() {
        use serde_json::json;
        let full = json!({
            "terrainDataUltra": {"terrainLayers": [{"GrassDensity": 0.7}, {"GrassDensity": 0.65}]},
            "terrainDataMed": {"terrainLayers": [{"GrassDensity": 0.5}, {"GrassDensity": 0.5}]},
            "terrainDataLow": {"terrainLayers": [{"GrassDensity": 0.0}]},
        });
        assert_eq!(layers(&full, 5).unwrap(), ("terrainDataUltra", &full["terrainDataUltra"]["terrainLayers"]));
        assert_eq!(layers(&full, 3).unwrap(), ("terrainDataMed", &full["terrainDataMed"]["terrainLayers"]));
        // High is missing; Low has another layer count: both keep Ultra.
        assert_eq!(layers(&full, 4).unwrap().0, "terrainDataUltra");
        assert_eq!(layers(&full, 2).unwrap().0, "terrainDataUltra");
        let only_ultra = json!({"terrainDataUltra": {"terrainLayers": [{"GrassDensity": 0}]}});
        assert_eq!(layers(&only_ultra, 2).unwrap().0, "terrainDataUltra");
        assert!(layers(&json!({}), 5).is_none());
        let mut owned = full.clone();
        let (name, taken) = take_layers(&mut owned, 3).unwrap();
        assert_eq!((name, taken), ("terrainDataMed", full["terrainDataMed"]["terrainLayers"].clone()));
        assert!(owned["terrainDataMed"]["terrainLayers"].is_null());
    }

    #[test]
    fn quality_words() {
        use serde_json::json;
        assert_eq!([2, 3, 4, 5, 9].map(requested_word), ["Low", "Med", "High", "Ultra", "Ultra"]);
        let v = json!({
            "terrainDataUltra": {"terrainLayers": [{}, {}]},
            "terrainDataMed": {"terrainLayers": [{}, {}]},
            "terrainDataLow": {"terrainLayers": [{}]},
        });
        assert_eq!(selected_word(&v, 3), Some("Med"));
        assert_eq!(selected_word(&v, 2), Some("Ultra"), "Low has another layer count");
        assert_eq!(selected_word(&v, 4), Some("Ultra"), "High is missing");
        assert_eq!(selected_word(&json!({}), 5), None);
    }
}
