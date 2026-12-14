//! Per-process original model and biome quality selection.
use d2r_quality::{QualitySettings, lod::{self, LodTable}};
use std::{path::PathBuf, sync::OnceLock};

pub fn settings() -> &'static QualitySettings {
    static SETTINGS: OnceLock<QualitySettings> = OnceLock::new();
    SETTINGS.get_or_init(QualitySettings::from_process_env)
}

/// Replace an ordinary default model with its installed detail variant. Explicit
/// source paths or an unchanged class keep the original caller's chosen file.
pub fn selected(logical: &str) -> Option<String> {
    let settings = settings();
    let (character, environment) = (settings.character_lod(), settings.environment_lod());
    if character == 0 && environment == 0 { return None; }
    static TABLE: OnceLock<Option<LodTable>> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let root = std::env::var_os("D2R_ROOT").map(PathBuf::from).unwrap_or_default().join(".local/extracted");
        let table = d2r_assets::gamefiles::read_under(&root, lod::PATH)
            .map_err(|e| e.to_string()).and_then(|b| LodTable::parse(&b));
        if let Err(e) = &table { eprintln!("Model detail: using original default assets: {e}"); }
        table.ok()
    }).as_ref()?;
    let group = table.find(logical)?;
    let wanted = if group.environment() { environment } else { character };
    if wanted == 0 { return None; }
    let resolved = lod::resolve(table, logical, None, character, environment);
    if resolved.lod.is_none() { return None; }
    let available = d2r_assets::gamefiles::active();
    if available.is_none_or(|g| g.contains(&resolved.path)) { return Some(resolved.path); }
    // A storage subset or mod can omit a view still described by the table.
    (0..resolved.lod?).rev().filter(|&level| group.has(level)).map(|level| {
        lod::resolve(table, logical, Some(level), character, environment).path
    }).find(|path| available.is_some_and(|g| g.contains(path)))
}

pub fn biome_tier() -> crate::captured_inputs::TerrainDataSet {
    use crate::captured_inputs::TerrainDataSet::*;
    match settings().environment_detail { 2 => Low, 3 => Med, 4 => High, _ => Ultra }
}
