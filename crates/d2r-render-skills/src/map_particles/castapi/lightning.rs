//! Lightning (skills.txt 49) for the map viewer. NEW WORK with no validated full-skill reference
//! (wiki Skills/Sorceress/049-Lightning, component-preview-only). The reference covers only the shared
//! light_cast_1 caster overlay, already played by cast's caster path (caster_plan).
//!
//! Chain, every link from the installed tables through the existing cast chain (`plan`, admitted as Fire Bolt):
//! - skills.txt 49: no `srvdofunc`, `srvmissile` lightningbolt -> classic default creation, one missile from the caster
//!   toward the target (D2MOO 2eef3a65 Skills.cpp:2557; D2R equivalence UNVERIFIED).
//! - missiles.txt lightningbolt: `pSrvDoFunc` 1 (straight basic missile), Vel 30, Range 25 frames, Light 4,
//!   `pCltDoFunc` 8 with CltParam1 3, `CltSubMissile1` lightninghit.
//! - data/hd/missiles/missiles.json lightningbolt -> lightningbolt.json -> Lightning.particles, entity offset (0, 4, 0).
//!
//! Open points (listed in the cast line; the skill ships ON with them):
//! - `pCltDoFunc` 8 (classic client lightning drawing) is not run; HYPOTHESIS: in HD the program's ribbon layers, whose
//!   points span the emission point to the moving owner, take its place. UNRESOLVED.
//! - no hits (no monsters; wall collision UNRESOLVED): `CltSubMissile1` lightninghit is a hit missile and is not
//!   created; its HD entity lightning_strike selects an empty filename for source skill "Lightning" anyway
//!   (wiki Technical/Source skill effect selection).
//! - the program is not the one of the reference Chain Lightning scene (Lightning_lightningStrike.particles); the
//!   per-event interpolation correction of that scene is a renderer/capture-host correction, not ported here.
use super::TableSkill;
use crate::map_particles::cast::{plan, MissilePlan, Read};

pub const SKILL_LIGHTNING: u32 = 49;
/// Original program of the lightningbolt HD entity (catalogue key check in the CPU test).
pub const LIGHTNING_PROGRAM: &str = "data/hd/vfx/particles/missiles/lightning_strike/Lightning.particles";

/// Pages and fixtures read for this port (castapi `sources()`, report header).
pub const LIGHTNING_SOURCES: &[&str] = &[
    "Lightning (component-preview-only: NEW WORK)",
    "Chain Lightning (shared caster, reference chain scene; program not swapped)",
    "Source skill effect selection (lightning_strike empty filename for source skill Lightning)",
    "reference coverage limited to the shared light_cast_1 caster",
    "installed tables: skills.txt 49, missiles.txt lightningbolt / lightninghit, missiles.json + lightningbolt.json",
];

/// The castapi registry entry: the table chain (default `plan` / `spawn`), ON by default.
pub static LIGHTNING: TableSkill = TableSkill { id: SKILL_LIGHTNING, sources: LIGHTNING_SOURCES, off: None };

/// The chain of skill 49 from the installed tables (the cast single-missile chain).
pub fn lightning_plan(read: Read) -> Result<MissilePlan, String> {
    let p = plan(read, SKILL_LIGHTNING)?;
    if p.subs.iter().any(|sp| sp.role != crate::map_particles::cast::SubRole::WallHit) {
        return Err(format!("missile {} has sub-missiles, outside the Lightning port", p.missile));
    }
    Ok(p)
}

/// Policy lines added to the cast single-missile lines.
pub fn lightning_policies() -> Vec<String> {
    vec![
        "Lightning: NEW WORK (no validated full-skill reference); chain from the installed tables through the cast single-missile chain".into(),
        "pCltDoFunc 8 (classic client lightning drawing) not run; HYPOTHESIS the program's ribbon layers (emission point to the moving owner) take its place in HD; UNRESOLVED".into(),
        "CltSubMissile1 lightninghit: a hit missile, not created (no hits); its HD entity selects an empty filename for source skill Lightning".into(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_from_the_tables() {
        let game = d2r_assets::gamefiles::require();
        let read = |rel: &str| game.read_io(rel).map_err(|e| format!("{rel}: {e}"));
        let p = lightning_plan(&read).unwrap();
        assert_eq!(p.creation, crate::map_particles::cast::Creation::Single);
        assert_eq!((p.missile.as_str(), p.vel, p.range_frames), ("lightningbolt", 30, 25.0));
        assert!(p.program.eq_ignore_ascii_case(LIGHTNING_PROGRAM), "{}", p.program);
        assert_eq!(p.offset, [0.0, 4.0, 0.0]);
        assert_eq!(p.light, Some(4));
        // (30 << 8) * 75 / 100 = 5760 Q16 per frame = 1.40625 subtiles, x 2 x 25 = 70.3125 world/s.
        assert_eq!(p.speed_world_per_s, 70.3125);
        // Caster overlay: light_cast_1 (caster_plan chain).
        assert!(p.caster.as_ref().is_some_and(|c| c.overlay == "light_cast_1"), "{:?}", p.caster);
    }
}
