//! The front-end stage environment follows the Camera3D widget's visual profile (`visDataPath`), not the
//! piece biome's time-of-day profiles.
//!
//! SOURCE: the front-end activation reads the widget's loaded visual
//! resource and duplicates it into the six time-of-day descriptors of the renderer, so the widget profile is the
//! environment at every time of day. The Sorceress audit records the same rule (the default prefab biome must not
//! override an explicit widget `visDataPath`). The ES Bestiary Cinematic (`Lighting::load`) applies the widget
//! profile the same way and matched the retail capture.
//!
//! Here every loaded biome's six profile slots name the active stage's widget profile ([`apply`] in
//! `Scene::new`, `realm HOOK`, before the admission rows, the display bloom and the atmosphere records read the
//! profiles; [`select_variant`] when the shown stage changes). The environment blend, exposure, key light, IBL
//! intensity, fog and bloom then come from that profile.
//!
//! UNRESOLVED:
//! - the widget's `iblDataPath` against the biome cubemap: the stage keeps the biome's cubemap and SH and prints
//!   whether they match (the cinematic checks the same equality).
//!
//! The display grading LUT (`gradingLutFile`) and bloom constants (`bloomCutoff`, `bloomIntensity`, `bloomSoftness`,
//! `bloomSoftnessMultiplier`) are synced per active stage in `FrontendScene::frame_depth` (`D2R_FE_DISPLAY_PROFILE=0`
//! disables the display profile sync).
//!
//! Off: `D2R_FE_VIS=0` (the piece biome's profiles, as before).
use crate::map_environment::{EXTRACTED_DATA, MapEnvironment};
use std::path::Path;
use std::sync::Mutex;

/// The widget profile rule applies unless `D2R_FE_VIS=0`.
pub fn on() -> bool {
    std::env::var("D2R_FE_VIS").map_or(true, |v| v != "0")
}

/// Six time-of-day descriptors (`TimeOfDay::ALL`).
const SLOTS: usize = 6;

/// The stages' (visDataPath, iblDataPath) of the scene being opened, taken by the scene's [`apply`].
static PENDING: Mutex<Option<Vec<(String, String)>>> = Mutex::new(None);

fn norm(p: &str) -> String {
    p.replace('\\', "/").to_ascii_lowercase()
}

pub(super) fn discard_pending() {
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).take();
}

/// Front-end open, before `Scene::new`: the stages' widget profiles (index = stage).
pub fn set(stages: Vec<(String, String)>) {
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = on().then_some(stages);
}

/// `Scene::new`, right after the environment load: loads every pending widget profile and points
/// every biome at the first stage's. No pending profiles (any other scene): nothing.
pub fn apply(root: &Path, env: &mut MapEnvironment) {
    let Some(stages) = PENDING.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
    let mut read = d2r_map::environment::file_reader(root.join(EXTRACTED_DATA));
    let mut loaded = 0;
    for (vis, ibl) in &stages {
        match env.data.load_profile(vis, &mut read) {
            Ok(()) => loaded += 1,
            Err(e) => println!("realm widget profile {vis} NOT loaded ({e:?}): its stage keeps the biome's profiles"),
        }
        let biomes: Vec<&str> = env.data.biomes.values().filter(|b| norm(&b.cubemap) == norm(ibl)).map(|b| b.path.as_str()).collect();
        if biomes.is_empty() {
            let have: Vec<&str> = env.data.biomes.values().map(|b| b.cubemap.as_str()).collect();
            println!("realm widget ibl {ibl}: no loaded biome has this cubemap (loaded {have:?}); the biome's cubemap and SH stay (UNRESOLVED)");
        } else {
            println!("realm widget ibl {ibl}: the biome cubemap matches ({biomes:?})");
        }
    }
    let first = stages.iter().map(|s| s.0.as_str()).find(|v| env.data.profiles.contains_key(*v));
    if let Some(vis) = first {
        point(env, vis);
    }
    println!("realm widget visual profiles: {loaded} of {} loaded; the stage environment follows the widget visDataPath in all six time-of-day slots (D2R_FE_VIS=0 off)", stages.len());
}

fn point(env: &mut MapEnvironment, vis: &str) -> usize {
    let mut changed = 0;
    for b in env.data.biomes.values_mut() {
        if b.visual_profiles.len() != SLOTS || b.visual_profiles.iter().any(|p| p != vis) {
            b.visual_profiles = vec![vis.to_string(); SLOTS];
            changed += 1;
        }
    }
    changed
}

/// Front-end frame: the shown stage's widget profile in every biome's slots (biomes loaded after the open
/// included). A profile that did not load leaves the slots as they are.
pub fn select_variant(env: &mut MapEnvironment, vis: &str) {
    if !on() || !env.data.profiles.contains_key(vis) {
        return;
    }
    let n = point(env, vis);
    if n > 0 {
        println!("realm widget visual profile {vis}: {n} biomes pointed at it");
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn norm_ignores_case_and_separators() {
        assert_eq!(super::norm("Data\\HD\\env\\IBL\\a.ibls"), "data/hd/env/ibl/a.ibls");
    }
}
