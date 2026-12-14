//! path: the unique mod missiles of a dying or damaged unique (fire, cold and lightning enchanted).
//!
//! SOURCE classic reference D2MOO 2eef3a65 `MonsterUnique.cpp` (the D2R equivalence is HYPOTHESIS throughout). The
//! umod callback table has a mode-change column (1), a MONUMOD event column (2) and a damaged column (4):
//! * 9 fire enchanted: `MONSTERUNIQUE_FireEnchantedModeChange` sets EVENTTYPE_MONUMOD at frame + 4 when a unique
//!   enters MONMODE_DEATH; the event runs `MONSTERUNIQUE_CastCorpseExplode`: missile monstercorpseexplode at the unit;
//!   max = `MONSTERUNIQUE_CalculatePercentage`(max HP, difficultylevels MonsterCEDamagePercent, 100) with the max HP of
//!   `DATATBLS_CalculateMonsterStatsByLevel`(STAT_LEVEL, flag 1) (monstats `maxHP` x monlvl `HP` / 100, `noRatio`
//!   unscaled); min = 60 % of max; physical = fire = (min + `RollLimited`(max - min)) << 6 on the unit seed;
//!   `SUNITDMG_SetMissileDamageFlagsForNearbyUnits` with radius difficulty + 4 and flags 0x581 (D2Common
//!   `UNITFINDS` test: players only, squared sub-tile distance <= radius^2, not dead or dying, attackable, valid target,
//!   not in a town room), not the owner, hostile, then the D2Common_11026 radial-barrier test;
//!   `MISSMODE_SetDamageFlags`: no to-hit roll, block / dodge (none on the base character), the critical roll, the
//!   missile hit class, then the damage (Seam A `missile_end`).
//! * 18 cold enchanted: `MONSTERUNIQUE_ColdEnchantedModeChange` (for mod 18 a unique only) at MONMODE_DEATH: frame + 4;
//!   the event runs `MONSTERUNIQUE_CastColdUniqueMissile`: `SKILLS_CreateMissileRing` coldunique at skill level
//!   max(STAT_LEVEL / 2, 1), 64 missiles toward the ring offsets (+-30 sub-tiles), the velocity of frostnova
//!   (`DATATBLS_GetMissileVelocityFromMissilesTxt(frostnova, 0)`, flag 4). coldunique has no CollideKill: it damages
//!   the character once (LastCollide) and flies on.
//! * 17 lightning enchanted: `MONSTERUNIQUE_LightningEnchantedModeChange` at MONMODE_GETHIT of a unique: frame + 2;
//!   `MONSTERUNIQUE_CastLightUniqueMissileIfNotGetHit` (damaged column) when the unique is damaged outside GETHIT; both
//!   run `MONSTERUNIQUE_CastLightUniqueMissile`: nothing within 10 frames of its last cast; else 8 lightunique
//!   missiles toward the unit's cell + (0,-1), (1,0), (0,1), (-1,0), two each with init arg 0 and 1, skill level
//!   max(STAT_LEVEL / 2, 1), `SKILLS_MissileInit_ChargedBolt` (lifetime min(Range, 77), path seed low = arg + the
//!   path's first point x, the Charged Bolt path type: the approved chargedbolt port). CollideKill: the first
//!   character contact ends the bolt.
//!
//! HOST POLICY: Normal difficulty, one player; the unit's death and get-hit come from the unit registry events (Died;
//! Hit with the get-hit clip = MONMODE_GETHIT; a soft Hit = the damaged column outside GETHIT; the order of the
//! damaged callback and the mode change of a get-hit is UNRESOLVED, the 10-frame guard keeps one cast either way); the
//! unit seed is a host stream (map seed, unit id); the event frames count the missile seam's own 25 Hz clock.
//! UNRESOLVED (not applied): the radial-barrier test and the town test of the corpse explosion; the lightunique wall
//! collision (open in the approved Charged Bolt version too); the lightunique drawing (the drawn missile seam is a
//! straight line) and the rest of the umod table (corpse poison cloud, nova, ...).
//! Off: `D2R_MONSTER_MISSILES=0` (the whole seam). Human approval: none.
use super::*;
use crate::map_player_hit::{unit_umods, ElemPart};
use crate::map_units::UnitEventKind;

/// SOURCE `SKILLS_CreateMissileRing` target offsets (sub-tiles).
pub const RING_X: [i64; 64] = [
    30, 29, 29, 28, 27, 26, 24, 23, 21, 19, 16, 14, 11, 8, 5, 2, 0, -2, -5, -8, -11, -14, -16, -19, -21, -23, -24, -26, -27, -28, -29, -29, -30, -29, -29, -28, -27, -26, -24, -23, -21, -19, -16, -14, -11, -8, -5, -2, 0, 2, 5, 8, 11, 14, 16, 19, 21, 23, 24, 26, 27, 28, 29, 29,
];
pub const RING_Y: [i64; 64] = [
    0, 2, 5, 8, 11, 14, 16, 19, 21, 23, 24, 26, 27, 28, 29, 29, 30, 29, 29, 28, 27, 26, 24, 23, 21, 19, 16, 14, 11, 8, 5, 2, 0, -2, -5, -8, -11, -14, -16, -19, -21, -23, -24, -26, -27, -28, -29, -29, -30, -29, -29, -28, -27, -26, -24, -23, -21, -19, -16, -14, -11, -8, -5, -2,
];
/// SOURCE `MONSTERUNIQUE_CastLightUniqueMissile` target offsets from the unit's cell.
pub const LIGHT_OFFSETS: [[i32; 2]; 4] = [[0, -1], [1, 0], [0, 1], [-1, 0]];
/// SOURCE: no lightning cast within this many frames of the last one.
pub const LIGHT_GUARD_FRAMES: u64 = 10;
/// SOURCE `SKILLS_MissileInit_ChargedBolt`: the lifetime cap.
pub const LIGHT_LIFETIME_CAP: i32 = 77;
/// Difficulty of the radius `difficulty + 4` (HOST POLICY Normal).
const DIFFICULTY: i32 = 0;
/// Host seed stream of the unit seed rolls (HOST POLICY).
const UMOD_SEED_STREAM: u64 = 0x1161_0D0D_5EED_0000;

/// What a unique mod casts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UmodCastKind {
    /// 9: fire enchanted death explosion.
    CorpseExplode,
    /// 18: cold enchanted death ring.
    ColdRing,
    /// 17: lightning enchanted bolts on a hit.
    LightBolts,
}

/// A cast scheduled by a mode change (EVENTTYPE_MONUMOD) or due now (the damaged column).
#[derive(Clone, Debug, PartialEq)]
pub struct UmodDue {
    pub due: u64,
    pub kind: UmodCastKind,
    pub unit: UnitId,
    pub monstats: String,
    pub world: [f32; 3],
    /// STAT_LEVEL of the unit.
    pub level: i32,
}

/// One cast that ran (or was refused), for the console, the report and the tests.
#[derive(Clone, Debug, PartialEq)]
pub struct UmodCast {
    pub frame: u64,
    pub kind: UmodCastKind,
    pub unit: UnitId,
    /// Missiles created (0: refused or withheld).
    pub missiles: usize,
    /// The damage roll on the character (1/256 life: physical + fire for the explosion) when it was in reach.
    pub hit256: Option<i32>,
    pub note: String,
}

/// A creation override of the next `launch` (the ring missiles).
#[derive(Clone, Debug, PartialEq)]
pub struct RingLaunch {
    pub vel: Option<i32>,
    pub how: String,
}

/// One lightunique bolt on the Charged Bolt path.
#[derive(Clone, Debug)]
pub struct LightBolt {
    pub serial: u64,
    pub owner: UnitId,
    pub monstats: String,
    pub owner_level: i32,
    /// Committed Q16 sub-tile positions after 0 ..= lifetime updates.
    pub positions: Vec<[i64; 2]>,
    pub lifetime: u32,
    pub updates: usize,
    pub age_s: f32,
    pub range256: [i32; 2],
    pub etype: String,
    pub seed: D2Seed,
    pub done: bool,
}

/// The unique mod missile state of the seam.
#[derive(Debug, Default)]
pub struct UmodState {
    pub cursor: u64,
    /// The seam's own 25 Hz frame and the carried fraction.
    pub frame: u64,
    pub acc: f64,
    pub due: Vec<UmodDue>,
    /// SOURCE `pMonsterData->dwDurielFlag`: the frame of the last lightning cast per unit.
    pub light_last: BTreeMap<UnitId, u64>,
    pub bolts: Vec<LightBolt>,
    pub casts: Vec<UmodCast>,
    pub ring_next: Option<RingLaunch>,
}

/// The fire enchanted death explosion of one unit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CorpseExplode {
    pub max_hp: i32,
    pub min: i32,
    pub max: i32,
    /// Physical = fire (1/256 life).
    pub dmg256: i32,
    /// Sub-tiles.
    pub radius: i32,
}

/// SOURCE `DATATBLS_CalculateMonsterStatsByLevel` flag 1 (max HP): monstats `maxHP` x monlvl `HP` of the level / 100
/// (`noRatio`: `maxHP`); the level clamps to the last monlvl record, a negative level gives 0.
pub fn monster_max_hp(t: &Tables, m: &MonsterDamage, level: i32) -> i32 {
    if t.monlvl_hp.is_empty() || level < 0 {
        return 0;
    }
    let lvl = level.min(t.monlvl_hp.len() as i32 - 1) as usize;
    if m.no_ratio {
        m.max_hp
    } else {
        apply_ratio(t.monlvl_hp[lvl], m.max_hp, 100)
    }
}

/// SOURCE `MONSTERUNIQUE_CastCorpseExplode` damage of `monstats` at STAT_LEVEL `level` (one `RollLimited` on `seed`).
pub fn corpse_explode(t: &Tables, monstats: &str, level: i32, seed: &mut D2Seed) -> Result<CorpseExplode, String> {
    let m = t.monsters.get(&monstats.to_ascii_lowercase()).ok_or_else(|| format!("monstats has no row {monstats}"))?;
    let ce = t.ce_dmg_pct.ok_or("difficultylevels has no MonsterCEDamagePercent")?;
    let max_hp = monster_max_hp(t, m, level);
    let max = apply_ratio(max_hp, ce, 100);
    let min = apply_ratio(max, 60, 100);
    let roll = seed.roll_limited(max - min) as i32;
    Ok(CorpseExplode { max_hp, min, max, dmg256: (min + roll) << 6, radius: DIFFICULTY + 4 })
}

/// SOURCE unit find of flags 0x581: squared sub-tile distance within the radius.
pub fn in_radius(centre: [i64; 2], cell: [i64; 2], radius: i32) -> bool {
    let (dx, dy) = (cell[0] - centre[0], cell[1] - centre[1]);
    dx * dx + dy * dy <= (radius as i64) * (radius as i64)
}

fn cell_of_world(w: [f32; 3]) -> [i64; 2] {
    cell_of(world_to_q16(w[0], w[2]))
}

impl MonsterMissiles {
    /// The unique mod casts made so far.
    pub fn umod_casts(&self) -> &[UmodCast] {
        &self.umod.casts
    }
    /// Live lightning bolts.
    pub fn light_bolts(&self) -> &[LightBolt] {
        &self.umod.bolts
    }

    /// One seam step: the clock, the registry events since the last step, the due casts and the bolts.
    pub(super) fn umod_step(&mut self, r: &UnitRegistry, player: [f32; 3], dt: f32) {
        if !self.on {
            return;
        }
        if dt > 0.0 {
            self.umod.acc += dt as f64 * HZ as f64;
            // HOST: a 1e-6 frame tolerance (an f32 step of 0.04 s gives 0.99999997 frames).
            let whole = (self.umod.acc + 1e-6).floor();
            self.umod.acc -= whole;
            self.umod.frame += whole as u64;
        }
        let events = r.events_since(&mut self.umod.cursor);
        let t = self.tables();
        if let Some(t) = &t {
            let now = self.umod.frame;
            for e in events {
                let (is_death, get_hit) = match &e.kind {
                    UnitEventKind::Died { .. } => (true, false),
                    UnitEventKind::Hit { .. } => (false, e.get_hit),
                    _ => continue,
                };
                let Some(u) = unit_umods(e.id) else { continue };
                if !u.unique {
                    continue;
                }
                let Some(m) = t.monsters.get(&e.monstats.to_ascii_lowercase()) else { continue };
                let level = u.level.unwrap_or(m.level);
                for &md in &u.mods {
                    let due = match (md, is_death) {
                        // Mode change to MONMODE_DEATH: EVENTTYPE_MONUMOD at frame + 4.
                        (9, true) => Some((now + 4, UmodCastKind::CorpseExplode)),
                        (18, true) => Some((now + 4, UmodCastKind::ColdRing)),
                        // Mode change to MONMODE_GETHIT: frame + 2; damaged outside GETHIT: now.
                        (17, false) => Some((if get_hit { now + 2 } else { now }, UmodCastKind::LightBolts)),
                        _ => None,
                    };
                    if let Some((due, kind)) = due {
                        self.umod.due.push(UmodDue { due, kind, unit: e.id, monstats: e.monstats.clone(), world: e.world, level });
                    }
                }
            }
            let now = self.umod.frame;
            let (ready, wait): (Vec<UmodDue>, Vec<UmodDue>) = std::mem::take(&mut self.umod.due).into_iter().partition(|d| d.due <= now);
            self.umod.due = wait;
            for d in ready {
                let cast = match d.kind {
                    UmodCastKind::CorpseExplode => self.corpse_explode_cast(t, &d, player),
                    UmodCastKind::ColdRing => self.cold_ring_cast(r, t, &d),
                    UmodCastKind::LightBolts => self.light_cast(t, &d),
                };
                println!(
                    "906 path unique mod {:?} unit {} {} level {} frame {}: {} missile(s){}; {}",
                    cast.kind,
                    cast.unit,
                    d.monstats,
                    d.level,
                    cast.frame,
                    cast.missiles,
                    cast.hit256.map_or(String::new(), |v| format!(", character hit roll {:.2} life", v as f32 / 256.0)),
                    cast.note
                );
                self.umod.casts.push(cast);
            }
        }
        self.step_bolts(player, dt);
    }

    fn corpse_explode_cast(&mut self, t: &Tables, d: &UmodDue, player: [f32; 3]) -> UmodCast {
        let frame = self.umod.frame;
        let mut seed = D2Seed::for_unit(self.map_seed ^ UMOD_SEED_STREAM, d.unit);
        let ce = match corpse_explode(t, &d.monstats, d.level, &mut seed) {
            Ok(c) => c,
            Err(e) => return UmodCast { frame, kind: d.kind, unit: d.unit, missiles: 0, hit256: None, note: format!("WITHHELD ({e})") },
        };
        // The drawn explosion (monstercorpseexplode at the unit, no flight: the damage below is the explosion's).
        if let Some((_, md)) = t.missiles.get("monstercorpseexplode") {
            self.serial += 1;
            self.launched.push(Launch {
                serial: self.serial,
                unit: d.unit,
                monstats: d.monstats.clone(),
                missile: md.name.clone(),
                plan_key: plan_key(md.id),
                origin: d.world,
                dir: [1.0, 0.0, 0.0],
                speed_world_per_s: 0.0,
                life_s: md.range.max(1) as f32 / HZ,
                shared: Arc::new(FlightShared::default()),
                policies: Vec::new(),
            });
        }
        let reach = in_radius(cell_of_world(d.world), cell_of_world(player), ce.radius);
        let mut applied = None;
        if reach {
            let parts = vec![ElemPart { etype: "fire".into(), dmg256: ce.dmg256, len: 0 }];
            applied = crate::map_player_hit::with_player(self.map_seed, |p| p.missile_end(d.unit, &d.monstats, "monstercorpseexplode", d.level.max(1), ce.dmg256 + ce.dmg256, parts)).flatten();
            if let Some(h) = &applied {
                crate::map_player_hit::publish_hits(vec![h.clone()]);
            }
        }
        UmodCast {
            frame,
            kind: d.kind,
            unit: d.unit,
            missiles: 1,
            hit256: reach.then_some(ce.dmg256 + ce.dmg256),
            note: format!(
                "SOURCE MONSTERUNIQUE_CastCorpseExplode (umod 9, EVENTTYPE_MONUMOD 4 frames after MONMODE_DEATH): max HP {} (monstats maxHP x monlvl HP / 100 at level {}), max {} = {} % (MonsterCEDamagePercent), min {} = 60 %, physical = fire = {:.2} life ((min + roll) << 6), radius {} sub-tiles (difficulty + 4, players, squared distance); character {}; HOST unit seed stream, UNRESOLVED radial-barrier and town tests not applied",
                ce.max_hp,
                d.level,
                ce.max,
                t.ce_dmg_pct.unwrap_or(0),
                ce.min,
                ce.dmg256 as f32 / 256.0,
                ce.radius,
                match (&applied, reach) {
                    (Some(h), _) => format!("in reach, applied by Seam A (life {:.2} of {:.2})", h.life256 as f32 / 256.0, h.max256 as f32 / 256.0),
                    (None, true) => "in reach, not applied (Seam A off or without tables)".into(),
                    (None, false) => "out of reach".into(),
                }
            ),
        }
    }

    fn cold_ring_cast(&mut self, r: &UnitRegistry, t: &Tables, d: &UmodDue) -> UmodCast {
        let frame = self.umod.frame;
        let refuse = |note: String| UmodCast { frame, kind: d.kind, unit: d.unit, missiles: 0, hit256: None, note };
        let Some((row, md)) = t.missiles.get("coldunique") else { return refuse("WITHHELD (coldunique not in the packed rows)".into()) };
        let Some(grid) = self.grid() else { return refuse("WITHHELD (no collision grid)".into()) };
        let level = (d.level / 2).max(1);
        // SOURCE DATATBLS_GetMissileVelocityFromMissilesTxt(frostnova, 0): Vel + 0 x VelLev / 8.
        let vel = t.missile_vel.get("frostnova").map(|&(v, _)| v);
        let mon = t.monsters.get(&d.monstats.to_ascii_lowercase());
        let how = format!(
            "SOURCE MONSTERUNIQUE_CastColdUniqueMissile (umod 18, EVENTTYPE_MONUMOD 4 frames after MONMODE_DEATH) / SKILLS_CreateMissileRing: 64 {} toward the ring offsets (+-30 sub-tiles), skill level max(STAT_LEVEL / 2, 1) = {level}, velocity {} (frostnova Vel, flag 4)",
            md.name,
            vel.map_or("of the row (no frostnova row)".to_string(), |v| v.to_string())
        );
        let (row, md) = (row.clone(), md.clone());
        let mut n = 0;
        for i in 0..64 {
            let target = [d.world[0] + 2.0 * RING_X[i] as f32, d.world[1], d.world[2] + 2.0 * RING_Y[i] as f32];
            self.umod.ring_next = Some(RingLaunch { vel, how: how.clone() });
            if self.launch(r, &grid, t, &row, &md, mon, 0, d.unit, &d.monstats, d.world, target, level, false, None).is_some() {
                n += 1;
            }
        }
        self.umod.ring_next = None;
        UmodCast { frame, kind: d.kind, unit: d.unit, missiles: n, hit256: None, note: how }
    }

    fn light_cast(&mut self, t: &Tables, d: &UmodDue) -> UmodCast {
        let frame = self.umod.frame;
        let refuse = |note: String| UmodCast { frame, kind: d.kind, unit: d.unit, missiles: 0, hit256: None, note };
        if let Some(&last) = self.umod.light_last.get(&d.unit) {
            if frame.abs_diff(last) < LIGHT_GUARD_FRAMES {
                return refuse(format!("SOURCE MONSTERUNIQUE_CastLightUniqueMissile: refused, {} frame(s) after the last cast (< 10)", frame.abs_diff(last)));
            }
        }
        let Some((_, md)) = t.missiles.get("lightunique") else { return refuse("WITHHELD (lightunique not in the packed rows)".into()) };
        let level = (d.level / 2).max(1);
        let elem = match elem_range(md, level) {
            Ok(Some(e)) => e,
            Ok(None) => return refuse("WITHHELD (lightunique has no EType)".into()),
            Err(e) => return refuse(format!("WITHHELD ({e})")),
        };
        self.umod.light_last.insert(d.unit, frame);
        let bolts = light_paths(md, level, cell_of_world(d.world));
        let bolts = match bolts {
            Ok(b) => b,
            Err(e) => return refuse(format!("WITHHELD ({e})")),
        };
        let owner_level = t.monsters.get(&d.monstats.to_ascii_lowercase()).map_or(1, |m| m.level.max(1));
        let n = bolts.len();
        for (positions, lifetime) in bolts {
            self.serial += 1;
            let seed = D2Seed::for_unit(self.map_seed ^ MISSILE_SEED_STREAM, self.serial);
            self.umod.bolts.push(LightBolt { serial: self.serial, owner: d.unit, monstats: d.monstats.clone(), owner_level, positions, lifetime, updates: 0, age_s: 0.0, range256: elem.1, etype: elem.0.clone(), seed, done: false });
        }
        UmodCast {
            frame,
            kind: d.kind,
            unit: d.unit,
            missiles: n,
            hit256: None,
            note: format!(
                "SOURCE MONSTERUNIQUE_CastLightUniqueMissile (umod 17: 2 frames after MONMODE_GETHIT, or at a hit outside GETHIT): 8 {} toward the cell + (0,-1) (1,0) (0,1) (-1,0), init arg 0 / 1, skill level {level}, {} {:?} /256, SKILLS_MissileInit_ChargedBolt path (approved chargedbolt port, seed low = target x + arg); UNRESOLVED wall collision and drawing",
                md.name, elem.0, elem.1
            ),
        }
    }

    /// The lightning bolts: path updates by age (local owner rule of the approved Charged Bolt port); a bolt whose
    /// cell footprint touches the character's hits it (CollideKill).
    fn step_bolts(&mut self, player: [f32; 3], dt: f32) {
        if self.umod.bolts.is_empty() {
            return;
        }
        let pc = cell_of_world(player);
        let map_seed = self.map_seed;
        let mut hits = Vec::new();
        for b in &mut self.umod.bolts {
            b.age_s += dt.max(0.0);
            let due = bolt_updates(b.age_s, b.lifetime);
            while b.updates < due && !b.done {
                b.updates += 1;
                let Some(p) = b.positions.get(b.updates) else {
                    b.done = true;
                    break;
                };
                let cell = p.map(|v| v >> 16);
                if d2r_game::missile_unit_hit::footprints_touch(1, cell, d2r_game::missile_unit_hit::PLAYER_SIZE, pc) {
                    let dmg = roll_damage256(&mut b.seed, b.range256);
                    hits.push((b.serial, b.owner, b.monstats.clone(), b.owner_level, dmg, b.etype.clone(), b.updates));
                    b.done = true;
                }
            }
            if b.updates >= b.lifetime as usize {
                b.done = true;
            }
        }
        self.umod.bolts.retain(|b| !b.done);
        for (serial, owner, monstats, level, dmg, etype, k) in hits {
            let parts = vec![ElemPart { etype: etype.clone(), dmg256: dmg, len: 0 }];
            let applied = crate::map_player_hit::with_player(map_seed, |p| p.missile_end(owner, &monstats, "lightunique", level, dmg, parts)).flatten();
            println!(
                "906 path unique mod lightunique {serial} of unit {owner} {monstats}: hits the character at update {k}, {etype} {:.2} life, {}",
                dmg as f32 / 256.0,
                if applied.is_some() { "applied by Seam A" } else { "not applied (Seam A off or without tables)" }
            );
            if let Some(h) = applied {
                crate::map_player_hit::publish_hits(vec![h]);
            }
            self.pass_hits.push((serial, "lightunique".into(), dmg));
        }
    }

    /// Seam A blows of the character contacts that did not remove their missile (coldunique of the cold ring).
    pub(super) fn deliver_pass_hits(&mut self) {
        let map_seed = self.map_seed;
        let mut out = Vec::new();
        for f in &mut self.flights {
            for (v, parts) in f.pass_hits.drain(..) {
                out.push((f.serial, f.owner, f.monstats.clone(), f.row.name.clone(), f.owner_level, v, parts));
            }
        }
        for (serial, owner, monstats, missile, level, v, parts) in out {
            let applied = crate::map_player_hit::with_player(map_seed, |p| p.missile_end(owner, &monstats, &missile, level, v, parts)).flatten();
            println!(
                "906 path monster missile {serial} {monstats} {missile}: hits the character and flies on (no CollideKill), roll {:.2} life, {}",
                v as f32 / 256.0,
                if applied.is_some() { "applied by Seam A" } else { "not applied (Seam A off or without tables)" }
            );
            if let Some(h) = applied {
                crate::map_player_hit::publish_hits(vec![h]);
            }
            self.pass_hits.push((serial, missile, v));
        }
    }
}

/// Path updates done at age `age_s` (the approved Charged Bolt local-owner rule: none before the first 25 Hz call,
/// then min(cap, calls + 1)).
pub fn bolt_updates(age_s: f32, cap: u32) -> usize {
    let outer = (age_s * HZ + 0.00001).floor().max(0.0) as usize;
    if outer == 0 {
        0
    } else {
        (outer + 1).min(cap as usize)
    }
}

/// The 8 lightunique paths from the unit's cell (Q16 positions, lifetime): SOURCE offsets and init args, the
/// approved Charged Bolt path (chargedbolt).
#[cfg(feature = "map-particles")]
pub fn light_paths(md: &MissileDamage, level: i32, origin: [i64; 2]) -> Result<Vec<(Vec<[i64; 2]>, u32)>, String> {
    use crate::map_particles::castapi::chargedbolt as cb;
    let vel = missile_vel(md, level);
    let lifetime = missile_range(md, level).clamp(0, LIGHT_LIFETIME_CAP) as u32;
    let o = [origin[0] as i32, origin[1] as i32];
    let mut out = Vec::new();
    for off in LIGHT_OFFSETS {
        let target = [o[0] + off[0], o[1] + off[1]];
        for arg in 0..2u32 {
            let seed = cb::Seed { low: (target[0] as u32).wrapping_add(arg), high: cb::PATH_HIGH_SEED };
            let path = cb::waypoints(o, target, seed, lifetime);
            let positions = cb::inner_positions(o, &path.points, cb::charged_bolt_velocity(vel), lifetime as usize).into_iter().map(|(p, _)| p).collect();
            out.push((positions, lifetime));
        }
    }
    Ok(out)
}

#[cfg(not(feature = "map-particles"))]
pub fn light_paths(_md: &MissileDamage, _level: i32, _origin: [i64; 2]) -> Result<Vec<(Vec<[i64; 2]>, u32)>, String> {
    Err("the Charged Bolt path port needs the map-particles feature".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_player_hit::{set_unit_umods, UMods};

    const MISSILES: &str = "Missile\t*ID\tVel\tMaxVel\tVelLev\tRange\tLevRange\tCollideType\tCollideKill\tLastCollide\tSize\tToHit\tSrcDamage\tHitShift\tpSrvDoFunc\tEType\tEMin\tEMax\tMinELev1\tMinELev2\tMinELev3\tMaxELev1\tMaxELev2\tMaxELev3\tELen\tELevLen1\tELevLen2\tELevLen3\tGetHit\tHitClass\tExplosion\n\
monstercorpseexplode\t117\t\t\t\t13\t\t\t\t1\t1\t\t\t8\t1\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t1\n\
frostnova\t119\t24\t24\t\t14\t\t3\t\t\t1\t\t\t\t1\t\t\t\t\t\t\t\t\t\t\t\t\t\t1\t48\t\n\
coldunique\t194\t24\t24\t\t14\t\t3\t\t1\t1\t\t\t8\t1\tcold\t6\t8\t4\t5\t6\t4\t5\t6\t75\t25\t25\t25\t\t\t\n\
lightunique\t195\t12\t12\t\t98\t\t3\t1\t1\t1\t\t\t8\t1\tltng\t1\t1\t2\t2\t2\t2\t2\t2\t\t\t\t\t1\t64\t\n";
    const MONSTATS: &str = "Id\tBaseId\tLevel\tnoRatio\tmaxHP\tA1MinD\tA1MaxD\tA1TH\nfallen1\tfallen1\t3\t\t200\t1\t4\t5\nsummon1\tsummon1\t3\t1\t70\t1\t4\t5\n";
    const MONLVL: &str = "Level\tTH\tDM\tHP\n0\t1\t1\t1\n1\t8\t2\t7\n2\t17\t3\t9\n3\t26\t3\t12\n";
    const DIFF: &str = "Name\tMonsterSkillBonus\tMonsterCEDamagePercent\nNormal\t0\t50\nNightmare\t3\t35\n";

    fn tables() -> Tables {
        Tables::parse(MISSILES.as_bytes(), MONSTATS.as_bytes(), MONLVL.as_bytes(), DIFF.as_bytes(), &["coldunique", "lightunique", "monstercorpseexplode"]).unwrap()
    }
    fn at(c: [i64; 2]) -> [f32; 3] {
        [(2 * c[0] + 1) as f32, 0.0, (2 * c[1] + 1) as f32]
    }
    /// A registry with `pad` idle units far away (so no parallel test shares the global umod entry), then the unique.
    fn world(pad: usize, unique: [i64; 2]) -> (UnitRegistry, UnitId) {
        let mut r = UnitRegistry::default();
        let mut k = UnitKind::blank("fallen1", "fallen1");
        k.size = [1, 1];
        k.hp_range = [1000, 1000];
        r.add_kind(k);
        for i in 0..pad {
            r.spawn(0, at([150, i as i64 + 5]), 0.0);
        }
        let id = r.spawn(0, at(unique), 0.0);
        (r, id)
    }
    fn seam(t: Tables) -> MonsterMissiles {
        let mut m = MonsterMissiles::new(77).with_tables(t);
        m.on = true;
        m.grid = Some(Arc::new(CollisionGrid { width: 200, height: 200, flags: vec![0; 40000], known: vec![1; 40000], sha256: String::new() }));
        m
    }

    #[test]
    fn corpse_explode_damage_and_reach_are_source() {
        let t = tables();
        // max HP at level 3: 200 x 12 / 100 = 24; max 50 % = 12; min 60 % = 7; (7 + roll(5)) << 6.
        let mut seed = D2Seed::for_unit(1, 2);
        let c = corpse_explode(&t, "fallen1", 3, &mut seed).unwrap();
        assert_eq!((c.max_hp, c.max, c.min, c.radius), (24, 12, 7, 4));
        assert!(c.dmg256 >= 7 << 6 && c.dmg256 < 12 << 6 && c.dmg256 % 64 == 0, "{c:?}");
        // noRatio (installed header case) keeps maxHP; the level clamps to the last monlvl record.
        assert!(t.monsters["summon1"].no_ratio);
        assert_eq!(monster_max_hp(&t, &t.monsters["summon1"], 3), 70);
        assert_eq!(monster_max_hp(&t, &t.monsters["fallen1"], 40), 24);
        assert_eq!(monster_max_hp(&t, &t.monsters["fallen1"], -1), 0);
        assert!(corpse_explode(&Tables { ce_dmg_pct: None, ..t.clone() }, "fallen1", 3, &mut seed).is_err());
        // Squared sub-tile distance: (4, 0) and (2, 3) are in, (3, 3) and (5, 0) are out.
        assert!(in_radius([10, 10], [14, 10], 4) && in_radius([10, 10], [12, 13], 4));
        assert!(!in_radius([10, 10], [13, 13], 4) && !in_radius([10, 10], [15, 10], 4));
        assert_eq!(t.missile_vel["frostnova"], (24, 0));
    }

    /// A unique with fire and cold enchanted dies: 4 frames later the explosion (character in reach) and the ring of
    /// 64 coldunique; one of them crosses the character once and flies on.
    #[test]
    fn unique_death_casts_the_corpse_explosion_and_the_cold_ring() {
        let (mut r, id) = world(130, [60, 60]);
        set_unit_umods(id, UMods { mods: vec![9, 18], unique: true, level: None });
        let mut m = seam(tables());
        let player = at([62, 61]);
        m.step(&mut r, player, 0.04);
        assert_eq!(r.damage(id, 1_000_000, "test", None), crate::map_units::UnitHitResult::Killed);
        // The seam sees the death at its next step (frame 2): the MONUMOD event is due at frame 6.
        for _ in 0..4 {
            m.step(&mut r, player, 0.04);
        }
        assert!(m.umod_casts().is_empty(), "the MONUMOD event is 4 frames after the death");
        m.step(&mut r, player, 0.04);
        let casts = m.umod_casts().to_vec();
        assert_eq!(casts.iter().map(|c| (c.kind, c.missiles)).collect::<Vec<_>>(), vec![(UmodCastKind::CorpseExplode, 1), (UmodCastKind::ColdRing, 64)]);
        let hit = casts[0].hit256.expect("the character stands 2 / 1 sub-tiles away (in the radius 4)");
        assert!(hit >= 2 * (7 << 6) && hit < 2 * (12 << 6), "{casts:?}");
        assert_eq!(m.flying(), 64);
        assert!(m.drain_launched().iter().any(|l| l.missile == "monstercorpseexplode" && l.speed_world_per_s == 0.0));
        for _ in 0..30 {
            m.step(&mut r, player, 0.04);
        }
        let cold: Vec<_> = m.pass_hits.iter().filter(|(_, n, _)| n == "coldunique").collect();
        assert!(!cold.is_empty(), "a ring missile crosses the character");
        // coldunique at level max(3 / 2, 1) = 1: (6..8) << 8 cold.
        assert!(cold.iter().all(|(_, _, v)| (6 << 8..=8 << 8).contains(v)), "{cold:?}");
        set_unit_umods(id, UMods::default());
        // A minion (not unique) casts nothing.
        let (mut r2, id2) = world(131, [60, 60]);
        set_unit_umods(id2, UMods { mods: vec![9, 18], unique: false, level: None });
        let mut m2 = seam(tables());
        m2.step(&mut r2, player, 0.04);
        r2.damage(id2, 1_000_000, "test", None);
        for _ in 0..8 {
            m2.step(&mut r2, player, 0.04);
        }
        set_unit_umods(id2, UMods::default());
        assert!(m2.umod_casts().is_empty());
    }

    /// Lightning enchanted: a hit casts 8 bolts on the Charged Bolt path (2 frames later after a get-hit), the guard
    /// refuses a cast within 10 frames, a bolt reaching the character hits it once.
    #[cfg(feature = "map-particles")]
    #[test]
    fn lightning_enchanted_bolts_with_the_ten_frame_guard() {
        let (mut r, id) = world(132, [80, 80]);
        set_unit_umods(id, UMods { mods: vec![17], unique: true, level: Some(4) });
        let mut m = seam(tables());
        let player = at([81, 80]);
        m.step(&mut r, player, 0.04);
        let _ = r.damage(id, 1, "test", None);
        for _ in 0..3 {
            m.step(&mut r, player, 0.04);
        }
        let casts = m.umod_casts().to_vec();
        assert_eq!(casts.len(), 1, "{casts:?}");
        assert_eq!((casts[0].kind, casts[0].missiles), (UmodCastKind::LightBolts, 8));
        let first = casts[0].frame;
        // A second hit within 10 frames is refused.
        let _ = r.damage(id, 1, "test", None);
        for _ in 0..3 {
            m.step(&mut r, player, 0.04);
        }
        let casts = m.umod_casts().to_vec();
        assert_eq!(casts.len(), 2);
        assert_eq!(casts[1].missiles, 0, "{casts:?}");
        assert!(casts[1].frame - first < 10);
        for _ in 0..40 {
            m.step(&mut r, player, 0.04);
        }
        // lightunique at level 2: (1 + 2) << 8 .. (1 + 2) << 8 lightning; the character beside the unique is hit.
        let bolts: Vec<_> = m.pass_hits.iter().filter(|(_, n, _)| n == "lightunique").collect();
        assert!(!bolts.is_empty() && bolts.len() <= 8, "{bolts:?}");
        assert!(bolts.iter().all(|(_, _, v)| *v == 3 << 8), "{bolts:?}");
        // After the guard a hit casts again.
        let _ = r.damage(id, 1, "test", None);
        for _ in 0..3 {
            m.step(&mut r, player, 0.04);
        }
        set_unit_umods(id, UMods::default());
        assert_eq!(m.umod_casts().last().map(|c| c.missiles), Some(8));
        // The paths: 8 bolts from the unit's cell centre, lifetime min(98, 77).
        let (_, md) = &tables().missiles["lightunique"];
        let p = light_paths(md, 2, [80, 80]).unwrap();
        assert_eq!(p.len(), 8);
        assert!(p.iter().all(|(pos, life)| *life == 77 && pos[0] == [80 * 65536 + 32768, 80 * 65536 + 32768]));
    }
}
