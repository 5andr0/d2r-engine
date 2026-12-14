//! PrimeFirewall (skills.txt 188, Diablo's "Fire Wall") as a castapi skill (diablo, diabskills).
//!
//! Port: the same server chain as the Sorceress Fire Wall 51, whose port is verified
//! ([`super::firewall`]): skills.txt 188 `srvdofunc 24` = `SKILLS_SrvDo024_FireWall` (D2MOO SkillSor.cpp:714):
//! two makers (`srvmissilea` = `vampirefirewallmaker`, missiles.txt pSrvDoFunc 6, Vel 12, Range 10) at the target
//! cell aiming T + (-vy, vx) and T + (vy, -vx), then the centre flame (`srvmissileb` = `vampirefirewall`, pSrvDoFunc 5,
//! Range 90) at T. The makers move by the ported native maker path ([`super::firewall::maker`]) and create one
//! flame per cell change (classic MISSMODE_SrvDo06: SubMissile1 `vampirefirewall` at the maker position).
//!
//! Program: `vampirefirewall` -> data/hd/missiles/ground_fire_small.json; no entity filter names PrimeFirewall, so the
//! default entity (sourceSkill "") is selected: `vfx_ground_fire_small.particles` (PORT of the source-filter
//! predicate, [`super::firewall::source_program`]).
//!
//! Open differences (first-cast console line and the report):
//! - release: AnimData DIS3HTH event frame 9 at speed 208 = game frame 12 = 0.48 s ([`super::diabskills`], SOURCE
//!   data + classic rule; HD clip phase UNRESOLVED);
//! - flame Range: the classic SubMissile1 keeps its own Range 90 (D2MOO SrvDo06, SOURCE classic); the native maker of
//!   the Sorceress Fire Wall picks firesmall / firemedium / firewall by RNG with range override 90 (firewall
//!   proof); whether the vampire maker picks the same way is UNRESOLVED (no proof for maker 130);
//! - maker clock (k + 1) / 25 s, walls ignored by the maker path, flame rotation identity, flames on the target floor:
//!   as firewall (HYPOTHESIS / UNRESOLVED there);
//! - town refusal of SrvDo024 not applied (the viewer casts in the camp, HOST POLICY as Fire Wall 51);
//! - the skill3 clip effects: the two vfx_diablo_skill3_fx hand effects play ([`super::diabclip`]); the hand
//!   object effects are WITHHELD (unit-part mesh effect, UNRESOLVED);
//! - no damage, no burning.
use super::super::cast::{caster_plan, MissilePlan, Read};
use super::diabskills::{diablo_release_from_tables, remember_release};
use super::firewall::{cell_of, flame_plan, flames, firewall_velocity, tables, FireWallTables};
use super::diabclip::{clip_units, plan_clip};
use super::{CastInput, CastSkill, Fixed, EffectUnit};

/// monstats S3 -> state machine clip `skill3` (map_avatar skill_clip).
pub const CLIP: &str = "skill3";
use std::sync::{Arc, Mutex};

pub const PRIME_FIREWALL: u32 = 188;
pub const PRIME_FIREWALL_NAME: &str = "PrimeFirewall";
pub const OFF_ENV: &str = "D2R_PRIMEFIREWALL";

pub const PRIME_FIREWALL_SOURCES: &[&str] = &[
    "PrimeFirewall (source-indexed, no render acceptance)",
    "demo skill naming (Fire Wall: PrimeFirewall 188, S3 hth skill3, vampirefirewallmaker 130 -> 131)",
    "Avatars and casts",
    "Firewall placement and lifecycle (the ported chain, firewall)",
    "SKILLS_SrvDo024_FireWall, MISSMODE_SrvDo06_MoltenBoulder_FireWallMaker, MISSMODE_SrvDo05_FireWall_ImmolationFire_MeteorFire_MoltenBoulderFirePath",
    "Fire Wall 51 placement, maker path and range checks (firewall)",
    "data/global/animdata.d2 DIS3HTH (release)",
];

/// Maker numbers and flame Range of the installed tables (recorded by `plan`).
static TABLES: Mutex<Option<FireWallTables>> = Mutex::new(None);

pub struct PrimeFirewall;
pub static PRIME_FIREWALL_SKILL: PrimeFirewall = PrimeFirewall;

impl CastSkill for PrimeFirewall {
    fn id(&self) -> u32 {
        PRIME_FIREWALL
    }
    fn sources(&self) -> &'static [&'static str] {
        PRIME_FIREWALL_SOURCES
    }
    fn off_switch(&self) -> Option<(&'static str, &'static str)> {
        Some((OFF_ENV, "turned off by D2R_PRIMEFIREWALL=0"))
    }
    fn plan(&self, read: Read) -> std::result::Result<MissilePlan, String> {
        let (t, s) = tables(read, PRIME_FIREWALL, PRIME_FIREWALL_NAME)?;
        let (release, _level, note) = diablo_release_from_tables(read, PRIME_FIREWALL_NAME)?;
        remember_release(PRIME_FIREWALL, release, note);
        let mut plan = flame_plan(PRIME_FIREWALL, PRIME_FIREWALL_NAME, &t);
        plan.range_frames = t.flame_range as f32;
        // diabclip: the skill3 clip's hand effects (monstats S3 -> skill3).
        plan_clip(read, &mut plan, CLIP)?;
        match caster_plan(read, &s) {
            Ok(c) => plan.caster = c,
            Err(e) => plan.caster_withheld = Some(e),
        }
        if let Ok(mut g) = TABLES.lock() {
            *g = Some(t);
        }
        Ok(plan)
    }
    fn spawn(&self, plan: &MissilePlan, cast: &CastInput) -> Option<std::result::Result<Vec<EffectUnit>, String>> {
        let t = TABLES.lock().ok().and_then(|g| g.clone());
        Some(t.ok_or_else(|| "PrimeFirewall tables not read".to_string()).map(|t| {
            let mut units = spawn_prime_wall(plan, cast, &t);
            let (clip, notes) = clip_units(plan, cast);
            if let Some(first) = units.first_mut() {
                first.policies.extend(notes);
            }
            units.extend(clip);
            units
        }))
    }
}

/// The flame units of one PrimeFirewall cast (centre first).
pub fn spawn_prime_wall(plan: &MissilePlan, cast: &CastInput, t: &FireWallTables) -> Vec<EffectUnit> {
    let caster = cell_of(cast.origin);
    let mut target = cell_of(cast.target);
    if target == caster {
        // As firewall: a zero caster-to-target vector gives a zero aim; one cell along the facing (HOST POLICY).
        target = [caster[0] + cast.facing[0].round() as i32, caster[1] + cast.facing[2].round() as i32];
    }
    let flames = flames(caster, target, t.maker_range, t.maker_vel);
    let y = cast.target[1];
    let life = plan.range_s();
    let mut units = Vec::new();
    for (i, (p, delay)) in flames.iter().enumerate() {
        let mut u = EffectUnit::ground(plan, cast, [p[0], y, p[1]], *delay, life);
        u.motion = Arc::new(Fixed { dir: [0.0, 0.0, 1.0] });
        u.label = if i == 0 { "PrimeFirewall centre flame".into() } else { "PrimeFirewall flame".into() };
        if i == 0 {
            u.policies = vec![
                format!("placement: skills.txt 188 srvdofunc 24 = SKILLS_SrvDo024_FireWall (D2MOO SkillSor.cpp:714; the chain verified for Fire Wall 51): makers {} at the target cell {target:?} aiming T + (-vy, vx) and T + (vy, -vx) from caster cell {caster:?}, centre {} at T (SOURCE / PORT)", t.maker, t.flame),
                format!("maker: {} Range {} updates, Vel {} -> stored {}; one child per update after a cell change at the pre-move position (PORT firewall native maker path); {} flames in this cast", t.maker, t.maker_range, t.maker_vel, firewall_velocity(t.maker_vel), flames.len()),
                format!("flames: {} Range {} frames = {} s (classic SrvDo06 SubMissile1 keeps its own Range, SOURCE classic; native RNG fire-size pick for maker 130 UNRESOLVED), effect.isRunning, then the source soft stop; program {} (source-filter predicate PORT: no PrimeFirewall filter -> default entity)", t.flame, t.flame_range, life, plan.program),
                format!("release: {} s after the cast start (AnimData DIS3HTH, diabskills; HD clip phase UNRESOLVED)", cast.release.time),
                "maker update clock (k + 1) / 25 s after the release (HYPOTHESIS, as firewall); maker program vfx_vampireFirewallMaker not played; maker path ignores walls (UNRESOLVED); flame rotation identity (UNRESOLVED); flames on the target floor height".into(),
                format!("town refusal of SrvDo024 not applied (HOST POLICY, as Fire Wall 51); skill3 clip effects: diabclip lines below; no damage; {OFF_ENV}=0 turns the skill off"),
            ];
        }
        units.push(u);
    }
    units
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> std::path::PathBuf {
        std::env::var("D2R_ROOT").map(std::path::PathBuf::from).unwrap_or_else(|_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."))
    }
    fn read(rel: &str) -> std::result::Result<Vec<u8>, String> {
        d2r_assets::gamefiles::require().read_io(rel).map_err(|e| format!("{rel}: {e}"))
    }

    #[test]
    fn prime_wall_layout() {
        // Caster west of the target; maker Range 10 (PrimeFirewall's vampirefirewallmaker), Vel 12.
        let f = flames([100, 100], [110, 100], 10, 12);
        assert_eq!(f[0], ([221.0, 201.0], 0.0));
        assert!(f.iter().all(|(p, _)| p[0] == 221.0), "{f:?}");
        assert!(f.len() > 1 + 8, "{}", f.len());
        assert!(f.iter().skip(1).all(|(_, d)| *d > 0.0 && *d <= 10.0 / 25.0));
    }

    #[test]
    #[ignore = "reads the installed tables (.local/extracted with data/global/animdata.d2)"]
    fn prime_firewall_plan_from_the_tables() {
        let (t, _) = tables(&read, PRIME_FIREWALL, PRIME_FIREWALL_NAME).unwrap();
        assert_eq!((t.maker.as_str(), t.flame.as_str()), ("vampirefirewallmaker", "vampirefirewall"));
        assert_eq!((t.maker_vel, t.maker_range, t.flame_range), (12, 10, 90));
        assert_eq!(t.entity, "ground_fire_small");
        assert_eq!(t.program, "data/hd/vfx/particles/missiles/ground_fire_small/vfx_ground_fire_small.particles");
        let plan = PRIME_FIREWALL_SKILL.plan(&read).unwrap();
        assert_eq!(plan.range_s(), 3.6);
        let r = super::super::diabskills::diablo_release(crate::map_avatar::AvatarId::Diablo, PRIME_FIREWALL).unwrap();
        assert_eq!(r.0.time, 0.48);
        assert!(super::super::diabskills::diablo_release(crate::map_avatar::AvatarId::Sorceress, PRIME_FIREWALL).is_none());
    }
}
