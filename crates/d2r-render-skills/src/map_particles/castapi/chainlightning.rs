//! chainlightning: Chain Lightning (skills.txt 53) for the map viewer, with monster targets (monster registry,
//! solved in [`super::units`]: SOURCE hit12 next-target rule, 1 damage per hit, reference impact on every hit).
//!
//! Internal preview components (wiki Skills/Sorceress/053-Chain Lightning, status component-preview-only):
//! - the framework plays the shared light_cast_1 caster (caster_plan).
//! - The impact captures use four seeds. As in the three-target scene, every unit hit plays the
//!   `lightning` overlay at the hit unit's floor position, with seed 0xC0FFEE01 + hit index.
//! - the flight of those scenes: the original program `Lightning_lightningStrike.particles` (missiles.txt
//!   chainlightning -> missiles.json chainlightningBolt) on an owner moving straight at 70.3125 world/s (Vel 30), with
//!   the original stop response observed at the end of the leg (owner frozen, effect stopped).
//! - The reference per-event position correction is the PVM's linear payload expansion
//!   with the event fraction (d2r-particles pvm funcs, D2R_SOURCE_LINEAR_F3 rule); nothing to add here.
//!
//! Chain from the installed tables: skills.txt 53 `srvdofunc` 26 = classic `SKILLS_SrvDo026_ChainLightning` (D2MOO
//! 2eef3a65 SkillSor.cpp:834-857, wiki Logic page): one `srvmissilea` chainlightning from the caster toward the target
//! (`SKILLS_CreateMissileAtOffset`) with the jump count set on it (`MISSILE_SetTargetX`, calc1: floor((lvl + 25) / 5)
//! = 5 at level 1, native proof on the wiki). The jumps happen in the hit function (`pSrvHitFunc` 12) on a unit
//! hit; with no unit on the line the missile flies its Range (25 frames) or stops at a wall.
use super::units::{self, impact_plan, impact_unit, schedule_damage, ChainRun, FlightGrid, LiveLegMotion};
use super::{unit_sub, CastInput, CastSkill, CastTicker, TickCtx, TickOut, EffectUnit};
use crate::map_particles::cast::{self, int, json_of, tsv_rows, Creation, MissilePlan, Read, MISSILES_JSON, MISSILES_TXT, SKILLS_TXT};
use d2r_game::missile_collision::{cell_of, world_to_q16, MissileRow};
use std::sync::OnceLock;

pub const SKILL_CHAIN: u32 = 53;
/// Original program of the chainlightningBolt HD entity (catalogue key check in the CPU test).
pub const CHAIN_PROGRAM: &str = "data/hd/vfx/particles/missiles/lightning_strike/Lightning_lightningStrike.particles";

/// Pages and fixtures read for this port (castapi `sources()`, report header).
pub const CHAIN_SOURCES: &[&str] = &[
    "Chain Lightning (reference caster, impact, three-target scene; component-preview-only)",
    "Chain Lightning targeting and timing (jump count, radius 20)",
    "Shared particle host contracts (per-event linear positions)",
    "Source skill effect selection",
    "MISSMODE_SrvHit12_ChainLightning_LightningStrike",
    "flight control (leg speed 70.3125, owner stop at contact)",
    "three-target scene and four impact seed captures",
    "installed tables: skills.txt 53, missiles.txt chainlightning, missiles.json + chainlightningBolt.json, overlays/common/lightning.json",
    "D2MOO 2eef3a65 (MIT) MissMode.cpp:2579-2644 SrvHit12, Skills.cpp FindNextAuraTarget / IterateAuraTargets",
    "crates/d2r-render/src/map_units.rs (monster unit registry), d2r-game missile_collision / missile_unit_hit (collide)",
];

/// What `spawn` needs from the tables, kept from `plan()` (viewer start).
#[derive(Clone, Debug)]
pub struct ChainTables {
    pub row: MissileRow,
    /// Missiles at the cast level: calc1 `ln34/par5` = (Param3 + (lvl - 1) * Param4) / Param5.
    pub budget: i32,
    /// Next-target radius (sub-tiles): missiles.txt HitPar1 if > 0, else aurarangecalc `par1` = Param1.
    pub radius: i64,
    /// The target overlay program (overlay `lightning`).
    pub impact: String,
}
static TABLES: OnceLock<ChainTables> = OnceLock::new();

/// The chain numbers from the skills.txt 53 row and the missile row.
pub fn chain_tables(s: &std::collections::BTreeMap<String, String>, row: MissileRow, impact: String, level: i32) -> Result<ChainTables, String> {
    let p = |k: &str| int(s, k).unwrap_or(0);
    if s.get("calc1").map(String::as_str) != Some("ln34/par5") || p("Param5") <= 0 {
        return Err(format!("skills.txt 53 calc1 {:?} / Param5 {}: the port covers ln34/par5", s.get("calc1"), p("Param5")));
    }
    let budget = (p("Param3") + (level - 1) * p("Param4")) / p("Param5");
    let radius = if row.srv_hit_par[0] > 0 {
        row.srv_hit_par[0] as i64
    } else if s.get("aurarangecalc").map(String::as_str) == Some("par1") {
        p("Param1").max(1) as i64
    } else {
        return Err(format!("skills.txt 53 aurarangecalc {:?}: the port covers par1", s.get("aurarangecalc")));
    };
    Ok(ChainTables { row, budget, radius, impact })
}

/// The castapi registry entry.
pub struct ChainLightning;
pub static CHAIN_LIGHTNING: ChainLightning = ChainLightning;

/// The plan of skill 53: plan refuses `srvdofunc` 26, so the missile row goes through `missile_unit_plan` and the caster
/// overlay through `caster_plan`.
pub fn chain_plan(read: Read) -> Result<MissilePlan, String> {
    let skills = tsv_rows(&read(SKILLS_TXT)?);
    let s = skills.iter().find(|r| int(r, "*Id") == Some(SKILL_CHAIN as i32)).ok_or("skills.txt has no row 53")?;
    if int(s, "srvdofunc") != Some(26) {
        return Err(format!("skills.txt 53 srvdofunc {:?}, the port covers 26", int(s, "srvdofunc")));
    }
    let missile = s.get("srvmissilea").filter(|v| !v.is_empty()).cloned().ok_or("skills.txt 53 has no srvmissilea")?;
    let missiles = tsv_rows(&read(MISSILES_TXT)?);
    let m = missiles.iter().find(|r| r.get("Missile") == Some(&missile)).ok_or(format!("missiles.txt has no row {missile}"))?;
    if int(m, "pSrvDoFunc") != Some(1) {
        return Err(format!("missile {missile} pSrvDoFunc {:?}, the port covers 1 (basic missile)", int(m, "pSrvDoFunc")));
    }
    let map = json_of(read, MISSILES_JSON)?;
    let name = s.get("skill").cloned().unwrap_or_default();
    let mut p = cast::missile_unit_plan(read, &map, m, SKILL_CHAIN, &name, Creation::Single, 0)?;
    p.caster = cast::caster_plan(read, s)?;
    let tsv = d2r_game::skills::Tsv::parse(&read(MISSILES_TXT)?);
    let row = MissileRow::find(&tsv, &missile).ok_or(format!("missiles.txt has no row {missile}"))?;
    let impact = units::overlay_program(read, units::TARGET_OVERLAY)?;
    let t = chain_tables(s, row, impact.clone(), cast::SKILL_LEVEL)?;
    let _ = TABLES.set(t);
    p.subs.push(unit_sub(impact_plan(SKILL_CHAIN, &name, &impact)));
    Ok(p)
}

/// Policy lines of the cast (console + report).
pub fn chain_policies(plan: &MissilePlan) -> Vec<String> {
    vec![
        format!("creation: srvdofunc 26 (D2MOO SkillSor.cpp:834 SKILLS_SrvDo026_ChainLightning): one {} from the caster toward the target, jump count floor((lvl + 25) / 5) = 5 at level 1 (AUTHORED level) set on it; D2R equivalence UNVERIFIED", plan.missile),
        format!("flight: PORT of the reference scene legs: {} world/s straight (Vel {}), program {} at entity offset {:?}", plan.speed_world_per_s, plan.vel, plan.program, plan.offset),
        "targets: monster registry, live on the 25 Hz cast tick: chainlive: the flying leg is traced again every game frame, each tick on the units of its frame (SOURCE: per-tick unit test; HYPOTHESIS: the registry of the ticker frame is what that tick's missile sees; D2R_CHAIN_LIVE=0 = the units of the leg's start frame), the next target is picked from the units alive at the hit frame (SOURCE: hit12 runs at the contact); a unit that died before the contact is no contact (the missile flies on); registry id order = classic GUID order (HYPOTHESIS)".into(),
        "connected targets: the server's living hostile monsters, plus the units published alive at this cast's press that the server's DEATH / DEAD reached since (the server's chain hits and kills them about 250 ms after the press, before our drawn leg scans): each stays a drawn candidate for one drawn hit; presentation only, the server owns hits, damage and deaths; a unit killed after the press by something else is also kept (HYPOTHESIS: rare within one cast); other players' pets are candidates (client limitation: 0x7A goes to the owner only)".into(),
        "hit: missile_collision trace with a unit probe (footprints_touch, row Size 2), CollideKill ends the missile, NextHit/NextDelay 4 immunity; hit12 next target = smallest id above the hit unit within the radius of the missile cell, else the smallest at or below; equality, budget <= 1 or no candidate stop (SOURCE)".into(),
        "jump: the new missile starts at the contact cell centre and aims at the target cell centre (HYPOTHESIS: classic integer sub-tile coordinates); drawn from the previous hit unit toward the next target (client rule, wiki)".into(),
        "damage: 1 per hit (AUTHORED) through damage at the contact time on the cast clock".into(),
        "impact: overlay lightning (ShockhitSm_overlay) at the hit unit's floor position at contact, seeds 0xC0FFEE01 + hit index (three-target fixture; after 3 hits the four reference seeds cycle, AUTHORED), 2 s window (reference capture length, AUTHORED)".into(),
        "stop: effect.isRunning false at the contact / Range end / wall: the reference scenes' original stop response (owner frozen, effect stopped)".into(),
        "open: a unit that walks into a leg after its start is not hit by that leg (the leg's end is fixed when it starts: the framework has no early unit end for a ticker unit); town rule not applied".into(),
    ]
}

impl CastSkill for ChainLightning {
    fn id(&self) -> u32 {
        SKILL_CHAIN
    }
    fn sources(&self) -> &'static [&'static str] {
        CHAIN_SOURCES
    }
    fn plan(&self, read: Read) -> Result<MissilePlan, String> {
        chain_plan(read)
    }
    /// The target overlay stands at an identity host (the reference impact capture); the bolt flies (default).
    fn pack_host(&self, plan: &MissilePlan) -> Option<crate::prepared::packaging::SimulationHost> {
        (plan.speed_world_per_s == 0.0 && plan.entity == units::TARGET_OVERLAY).then(units::impact_pack_host)
    }
    /// No unit at the cast start: the legs come from the live ticker ([`ChainTicker`]).
    fn spawn(&self, _plan: &MissilePlan, cast: &CastInput) -> Option<Result<Vec<EffectUnit>, String>> {
        // A caster in town at the release builds no chain and pays nothing.
        if let Some(refused) = crate::classfx::chain_lightning::release_town(cast.origin) {
            return Some(Err(refused));
        }
        Some(Ok(Vec::new()))
    }
    /// The chain on the live registry, one game frame at a time.
    fn ticker(&self, _plan: &MissilePlan, cast: &CastInput) -> Option<Box<dyn CastTicker>> {
        let mut t = TABLES.get()?.clone();
        // Ordinary Play sets the first missile's jump budget at the skill rank.
        if let Some(budget) = crate::classfx::chain_lightning::budget() {
            t.budget = budget;
        }
        let release = cast.release.time.max(0.0);
        let release_frame = ((release * HZ_CHAIN).floor() as u32).max(1);
        let fg = FlightGrid::new(cast.grid.clone(), cell_of(world_to_q16(cast.origin[0], cast.origin[2])), 200);
        let run = ChainRun::new(t.row.clone(), t.budget, t.radius, cast.origin, cast.facing, release_frame);
        // The connected targets of this cast's press (cast `start_part`).
        let press = units::press_targets();
        Some(Box::new(ChainTicker { t, fg, run, lag_s: (release - release_frame as f32 / HZ_CHAIN).max(0.0), press }))
    }
}

const HZ_CHAIN: f32 = 25.0;

/// One running chain: the live run and the flight grid of the cast.
pub struct ChainTicker {
    pub t: ChainTables,
    pub fg: FlightGrid,
    pub run: ChainRun,
    /// The release's fraction of a game frame: every leg, hit and impact starts this much after its frame, so the
    /// timing equals the release-relative schedule of the reference scenes.
    pub lag_s: f32,
    /// The connected targets published at this cast's press; one the server's
    /// DEATH / DEAD reaches during the cast stays a drawn candidate (`units::kept_targets`).
    pub press: Vec<(u64, u8)>,
}

impl CastTicker for ChainTicker {
    fn frame(&mut self, frame: u32, ctx: &TickCtx) -> TickOut {
        // The connected client's server monsters join the registry units;
        // include the press-set units the server killed since the press (kept, one drawn hit each).
        let units = units::chain_targets_kept(&self.press);
        let step = self.run.frame(&self.fg, frame, &units);
        let plan = ctx.plan;
        let mut out = Vec::new();
        for leg in &step.legs {
            // Trace every leg's start, aim, traced end and the nearest candidates (cells,
            // footprints), so a connected run shows why a leg found no unit.
            let from = cell_of(world_to_q16(leg.anchor[0], leg.anchor[2]));
            let mut near: Vec<(i64, u64, [i64; 2], u8)> = units.iter().map(|u| {
                let c = u.cell();
                ((c[0] - from[0]).abs() + (c[1] - from[1]).abs(), u.id, c, u.size)
            }).collect();
            near.sort();
            if leg.index > 0 {
                near.truncate(5);
            }
            println!("906 sorclight Chain Lightning leg {} at game frame {frame}: from cell {from:?} dir [{:.3}, {:.3}], traced end {:?} after {:.3} s; {} candidate(s) ({} kept since the press), {} published connected target(s); nearest (cell distance, id, cell, size): {near:?}", leg.index, leg.dir[0], leg.dir[2], leg.end, leg.life_s, units.len(), units.iter().filter(|u| u.hp == units::KEPT_HP && units::connected_id(u.id)).count(), units::published_count());
            let mut u = EffectUnit::missile(plan, ctx.cast, leg.anchor, leg.dir, 0.0);
            u.delay_s = self.lag_s;
            if leg.index == 0 {
                u.track = plan.track_transition.filter(|t| *t > 0.0).zip(ctx.cast.release_rel);
                u.policies = chain_policies(plan);
                u.policies.extend(crate::classfx::chain_lightning::policy());
            }
            u.life_s = leg.life_s;
            u.motion = std::sync::Arc::new(LiveLegMotion { dir: leg.dir, speed: plan.speed_world_per_s, life: leg.live.clone() });
            u.running_for_life = true;
            u.label = format!("{} {}", plan.skill_name, leg.index);
            out.push(u);
        }
        for h in &step.hits {
            // A connected target's damage is the server's (0x0C / mode packets); only the impact is drawn here.
            if !units::connected_id(h.id) {
                schedule_damage(self.lag_s, h.id, &plan.skill_name, Some(&plan.missile));
            }
            let mut i = impact_unit(&self.t.impact, ctx.cast, h.pos, 0.0, h.index, &format!("{} impact", plan.skill_name));
            i.delay_s = self.lag_s;
            out.push(i);
            println!("906 sorclight Chain Lightning: hit {} on unit {} at game frame {frame}", h.index, h.id);
        }
        if step.done {
            println!("906 sorclight Chain Lightning: {} hit(s), chain ended at game frame {frame} ({} live unit(s), budget {}, radius {})", self.run.hits(), units.len(), self.t.budget, self.t.radius);
        }
        TickOut { units: out, done: step.done }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chain_plan_from_the_tables() {
        let game = d2r_assets::gamefiles::require();
        let read = |rel: &str| game.read_io(rel).map_err(|e| format!("{rel}: {e}"));
        let p = CHAIN_LIGHTNING.plan(&read).unwrap();
        assert_eq!((p.missile.as_str(), p.vel, p.range_frames), ("chainlightning", 30, 25.0));
        assert!(p.program.eq_ignore_ascii_case(CHAIN_PROGRAM), "{}", p.program);
        // Reference scenes: leg speed 70.3125 world/s; source bolt entity height 4.
        assert_eq!(p.speed_world_per_s, 70.3125);
        assert_eq!(p.offset[1], 4.0);
        assert_eq!(p.subs.len(), 1);
        assert!(super::units::is_hit_program(&p.subs[0].plan.program), "{}", p.subs[0].plan.program);
        let t = TABLES.get().unwrap();
        assert_eq!((t.budget, t.radius, t.row.size, t.row.next_delay), (5, 20, 2, 4));
        assert!(p.caster.as_ref().is_some_and(|c| c.overlay == "light_cast_1"), "{:?}", p.caster);
        assert!(super::super::lookup_skill(53).is_some());
        eprintln!("chain plan: entity {} offset {:?} track {:?} light {:?}", p.entity, p.offset, p.track_transition, p.light);
    }
}
