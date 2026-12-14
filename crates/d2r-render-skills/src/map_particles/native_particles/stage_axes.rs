//! The native coordinate selector for the front-end stage's environment placements.
//!
//! Selector 0 (Right +X / Up +Y / Forward -Z) is the only value the original initialiser and reset write.
//! The effect.axis* callbacks read the signed-axis table
//! at that selector, so an identity-owner placement in the Y-up stage world gets effect.axisUp = +Y.
//! The live VM keeps the reference Z-up mapping by default (`InstanceConfig::native_axes = false`). That stood the
//! select-stage floor haze (mode 5, effect.axisUp as the plane normal) on edge: the column behind the select hero.
//!
//! Scope: placements of the realm character create and select stages only. Their entity source is the
//! front-end preset path (`data/hd/env/preset/ui/*.json`, `frontend::collect`). Other hosts (camp, gameplay,
//! the cinematic stage with its `frontendact2/act*` sources) are unchanged.
//! `D2R_FE_AXES=0` = the former reference mapping.

use super::ParticleInstance;

/// True for an environment placement of the realm front-end stage while the switch is on.
pub fn native_axes(instance: &ParticleInstance) -> bool {
    on() && stage_source(&instance.source)
}

fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_FE_AXES").map_or(true, |v| v != "0"))
}

fn stage_source(source: &str) -> bool {
    let s = source.replace('\\', "/").to_ascii_lowercase();
    s.starts_with("data/hd/env/preset/ui/") && s.ends_with(".json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_front_end_stage_sources_take_selector0() {
        assert!(stage_source("data/hd/env/preset/ui/frontendact2.json"));
        assert!(stage_source("data/hd/env/preset/ui/charactercreate.json"));
        assert!(stage_source("Data/HD/env/preset/UI/FrontEndAct2.json"));
        for other in ["frontendact2/act1", "frontendact2/act2", "gameplay", "data/hd/env/preset/act1/outdoors/town.json", ""] {
            assert!(!stage_source(other), "{other}");
        }
    }
}
