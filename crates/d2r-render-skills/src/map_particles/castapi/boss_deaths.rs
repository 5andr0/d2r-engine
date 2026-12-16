//! Client-only boss death-event VFX controls in connected gameplay.
//!
//! Strictly driven by installed D2R `missiles.txt` / `missiles.json` / `.particles` rows:
//! - Blood Raven (`brdeathcontrol` 284, `pCltDoFunc 21`, Range 375):
//!   `brdeathsmokenu`, `brdeathspiritnu`, radial `brdeathlightningbolt` (`Lightning_BR.particles`) +
//!   `brdeathlightninghit` (`LightningStrike.particles`), with `bloodraven_mist_begin` /
//!   `bloodraven_mist_loop` / `bloodraven_mist_end` and `amazon_lightning_1` audio cues.
//! - Duriel (`durieldeathcontrol` 363, `pCltDoFunc 36`, Range 400):
//!   falling `durieldeathrock` (`Duriel_rock_large.particles`) shattering into `durieldeathdebris`
//!   (`Duriel_rock_small.particles`), with `andariel_rock_1` audio cues (paired with `DURIEL_DEATH` shake).
//! - Mephisto (`mephistodeathcontrol` 299, `pCltDoFunc 26`, Range 275 + `mephistohole*` 358..362):
//!   opening chasm `mephistoholebirth` -> `mephistoholeneutral` -> `mephistoholedeath` -> `mephistoholedead`,
//!   radiating `mephistofirewallmaker` -> `mephistofirewall`, and erupting `mephistoflyingrocksbig` ->
//!   `mephistoexplosionbig` + `mephistoflyingrockssmall` -> `mephistoexplosionsmall`, with
//!   `sorceress_fireball_impact_1`, `sorceress_firebolt_impact_1`, and bounded `object_fire_loop_magic`.
//! - Baal (`baalfx control` 625, `pCltDoFunc 64`, Range 650):
//!   `baalfx baal head appear`, rising `baalfx baal head 1..3`, fleeing `baalfx spirit 1`, and
//!   falling `baalfx tyreal debris 1..3` -> `baalfx tyreal debris break`, with `baal_deathhead_2..3`,
//!   `quest_hellforge_soul_1`, and `andariel_rock_1` audio cues (paired with `WORLDSTONE` shake).
//! - Shenk the Overseer (`overseercontrol` 602, `pCltDoFunc 61`, Range 500; SuperUnique `Siege Boss`):
//!   Act V catapult bombardment around Shenk's death point using `catapult meteor ball` ->
//!   `catapult meteor fire`, `catapult spike ball` -> `catapult spike explosion`,
//!   `catapult cold ball` -> `catapult cold explosion`, `catapult plague ball` ->
//!   `catapult plague cloud`, and `catapultchargedball` -> `catapultchargedballbolt`, with
//!   `catapult_hit_1`, `sorceress_fireball_impact_1`, `sorceress_iceblast_impact_1`, and `amazon_lightning_1`.
//!
//! Off switch: `D2R_BOSS_DEATH_FX=0`.

use super::andariel::{fixed_unit, row_plan, seed_of, server_pose, Cue, Seed};
use super::{EffectUnit, Straight};
use crate::map_particles::cast::{json_of, tsv_rows, MissilePlan, Read, MISSILES_JSON, MISSILES_TXT};
use crate::map_particles::diablo::CLASSIC_HZ;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

pub const OFF_ENV: &str = "D2R_BOSS_DEATH_FX";
pub const PACK_KEY_BASE: u32 = 0x1208_C000;

pub fn on() -> bool {
    std::env::var(OFF_ENV).map_or(true, |v| v.trim() != "0")
}

/// Prepared-cache parameter tag so new boss death missile bundles repack cleanly.
pub fn params() -> &'static str {
    if on() { " boss-death-fx" } else { "" }
}

/// Duriel falling rock and shattering debris programs (`Diablo_Standard_Mesh.pkma` with GR2 rock albedo).
pub const DURIEL_ROCK_PROGRAMS: [&str; 2] = [
    "data/hd/vfx/particles/missiles/rock_large/duriel_rock_large.particles",
    "data/hd/vfx/particles/missiles/rock_small/duriel_rock_small.particles",
];

/// True when `source` is a Duriel death falling-rock/debris program needing GR2 `StandardMaterial` albedo.
pub fn is_duriel_rock_program(source: &str) -> bool {
    let norm = source.replace('\\', "/");
    DURIEL_ROCK_PROGRAMS.iter().any(|p| p.eq_ignore_ascii_case(norm.trim()))
}

/// Installed `missiles.txt` rows packed for client-only boss death controls.
pub const ROWS: &[&str] = &[
    // Blood Raven (brdeathcontrol 284)
    "brdeathlightningbolt",
    "brdeathlightninghit",
    "brdeathsmokenu",
    "brdeathspiritnu",
    // Duriel (durieldeathcontrol 363)
    "durieldeathrock",
    "durieldeathdebris",
    // Mephisto (mephistodeathcontrol 299 + mephistohole* 358..362)
    "mephistofirewallmaker",
    "mephistofirewall",
    "mephistoflyingrocksbig",
    "mephistoexplosionbig",
    "mephistoflyingrockssmall",
    "mephistoexplosionsmall",
    "mephistoholebirth",
    "mephistoholeneutral",
    "mephistoholedeath",
    "mephistoholedead",
    // Baal (baalfx control 625)
    "baalfx baal head appear",
    "baalfx baal head 1",
    "baalfx baal head 2",
    "baalfx baal head 3",
    "baalfx spirit 1",
    "baalfx tyreal debris 1",
    "baalfx tyreal debris 2",
    "baalfx tyreal debris 3",
    "baalfx tyreal debris break",
    // Shenk the Overseer (overseercontrol 602)
    "catapult meteor ball",
    "catapult meteor fire",
    "catapult spike ball",
    "catapult spike explosion",
    "catapult cold ball",
    "catapult cold explosion",
    "catapult plague ball",
    "catapult plague cloud",
    "catapultchargedball",
    "catapultchargedballbolt",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BossDeathKind {
    BloodRaven,
    Duriel,
    Mephisto,
    Baal,
    Shenk,
}

#[derive(Clone, Copy, Debug)]
pub struct BossDeath {
    pub kind: BossDeathKind,
    pub monster: u32,
    pub seed: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpawnItem {
    pub frame: u32,
    pub row: &'static str,
    /// Offset from the boss death point in subtiles.
    pub offset: [f32; 2],
    /// Optional straight-line heading (unit XZ) when moving outward/along a path.
    pub dir: Option<[f32; 2]>,
    /// Optional override of life duration in frames (None = missile row Range).
    pub life_frames: Option<u32>,
}

/// Optional bounded looping sound played alongside a boss death control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoopCue {
    pub sound: &'static str,
    pub start_frame: u32,
    pub end_frame: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeathSchedule {
    pub spawns: Vec<SpawnItem>,
    pub cues: Vec<Cue>,
    pub loop_cue: Option<LoopCue>,
}

fn rand_disc(seed: &mut Seed, radius: i32) -> [f32; 2] {
    let span = (2 * radius + 1).max(1) as u32;
    for _ in 0..6 {
        let dx = seed.rand(span) as i32 - radius;
        let dy = seed.rand(span) as i32 - radius;
        if dx * dx + dy * dy <= radius * radius {
            return [dx as f32, dy as f32];
        }
    }
    [0.0, 0.0]
}

fn rand_dir(seed: &mut Seed) -> [f32; 2] {
    let idx = seed.rand(32) as f32;
    let a = idx * std::f32::consts::TAU / 32.0;
    [a.cos(), a.sin()]
}

/// Pure deterministic schedule of visual spawns and sound cues for a boss death control.
pub fn schedule(kind: BossDeathKind, seed_word: u32) -> DeathSchedule {
    let mut seed = Seed::new(seed_word);
    let mut spawns = Vec::new();
    let mut cues = Vec::new();
    let mut loop_cue = None;

    match kind {
        BossDeathKind::BloodRaven => {
            // `brdeathsmokes1` (60f) -> `brdeathsmokenu` (340f); `brdeathspirits1` (60f) -> `brdeathspiritnu` (340f).
            cues.push(Cue { frame: 0, sound: "bloodraven_mist_begin", offset: [0.0; 2] });
            loop_cue = Some(LoopCue { sound: "bloodraven_mist_loop", start_frame: 60, end_frame: 380 });
            cues.push(Cue { frame: 380, sound: "bloodraven_mist_end", offset: [0.0; 2] });
            spawns.push(SpawnItem { frame: 40, row: "brdeathsmokenu", offset: [0.0; 2], dir: None, life_frames: Some(340) });
            spawns.push(SpawnItem { frame: 40, row: "brdeathspiritnu", offset: [0.0; 2], dir: None, life_frames: Some(340) });

            // `brdeathcontrol` (Range 375, CltParam1 20): periodic radial lightning bolts (`brdeathlightningbolt`,
            // TravelSound `amazon_lightning_1`) with `brdeathlightninghit` impact flash.
            let mut f = 15u32;
            while f <= 355 {
                let bursts = if (100..=260).contains(&f) { 2 } else { 1 };
                for _ in 0..bursts {
                    let dir = rand_dir(&mut seed);
                    spawns.push(SpawnItem {
                        frame: f,
                        row: "brdeathlightningbolt",
                        offset: [0.0; 2],
                        dir: Some(dir),
                        life_frames: None,
                    });
                    let hit_r = 4.0 + (seed.rand(8) as f32);
                    let hit_off = [dir[0] * hit_r, dir[1] * hit_r];
                    spawns.push(SpawnItem {
                        frame: f + 6,
                        row: "brdeathlightninghit",
                        offset: hit_off,
                        dir: None,
                        life_frames: None,
                    });
                    cues.push(Cue { frame: f, sound: "amazon_lightning_1", offset: [0.0; 2] });
                }
                f += 20;
            }
        }
        BossDeathKind::Duriel => {
            // `durieldeathcontrol` (Range 400): falling rocks across the lair (`durieldeathrock`, Range 40)
            // shattering into `durieldeathdebris` shards (`andariel_rock_1` HitSound).
            let mut f = 20u32;
            while f <= 340 {
                let count = if (75..=225).contains(&f) { 2 } else { 1 };
                for _ in 0..count {
                    let off = rand_disc(&mut seed, 14);
                    spawns.push(SpawnItem {
                        frame: f,
                        row: "durieldeathrock",
                        offset: off,
                        dir: None,
                        life_frames: Some(18),
                    });
                    let hit_f = f + 14;
                    cues.push(Cue { frame: hit_f, sound: "andariel_rock_1", offset: off });
                    for _ in 0..3 {
                        let d = rand_dir(&mut seed);
                        spawns.push(SpawnItem {
                            frame: hit_f,
                            row: "durieldeathdebris",
                            offset: off,
                            dir: Some(d),
                            life_frames: Some(25),
                        });
                    }
                }
                f += 14;
            }
        }
        BossDeathKind::Mephisto => {
            // Chasm lifecycle beneath Mephisto: delay 50 -> birth 25 -> neutral 225 -> death 25 -> dead 400.
            spawns.push(SpawnItem { frame: 50, row: "mephistoholebirth", offset: [0.0; 2], dir: None, life_frames: Some(25) });
            spawns.push(SpawnItem { frame: 75, row: "mephistoholeneutral", offset: [0.0; 2], dir: None, life_frames: Some(225) });
            spawns.push(SpawnItem { frame: 300, row: "mephistoholedeath", offset: [0.0; 2], dir: None, life_frames: Some(25) });
            spawns.push(SpawnItem { frame: 325, row: "mephistoholedead", offset: [0.0; 2], dir: None, life_frames: Some(250) });

            loop_cue = Some(LoopCue { sound: "object_fire_loop_magic", start_frame: 16, end_frame: 275 });

            // `mephistodeathcontrol` (Range 275, CltParam1 16, CltParam2 4, CltParam3 20):
            // radiating `mephistofirewallmaker` trails dropping `mephistofirewall` flames.
            let mut f = 16u32;
            while f <= 240 {
                let dir = rand_dir(&mut seed);
                spawns.push(SpawnItem {
                    frame: f,
                    row: "mephistofirewallmaker",
                    offset: [0.0; 2],
                    dir: Some(dir),
                    life_frames: Some(40),
                });
                for step in 1..=7 {
                    let dist = (step as f32) * 1.4;
                    spawns.push(SpawnItem {
                        frame: f + step * 5,
                        row: "mephistofirewall",
                        offset: [dir[0] * dist, dir[1] * dist],
                        dir: None,
                        life_frames: Some(30),
                    });
                }
                f += 24;
            }

            // Erupting `mephistoflyingrocksbig` -> `mephistoexplosionbig` + secondary `mephistoflyingrockssmall` -> `mephistoexplosionsmall`.
            let mut rf = 12u32;
            while rf <= 252 {
                let dir = rand_dir(&mut seed);
                let dist = 3.0 + (seed.rand(10) as f32);
                let land = [dir[0] * dist, dir[1] * dist];
                spawns.push(SpawnItem {
                    frame: rf,
                    row: "mephistoflyingrocksbig",
                    offset: [0.0; 2],
                    dir: Some(dir),
                    life_frames: Some(14),
                });
                let hit_f = rf + 14;
                spawns.push(SpawnItem {
                    frame: hit_f,
                    row: "mephistoexplosionbig",
                    offset: land,
                    dir: None,
                    life_frames: None,
                });
                cues.push(Cue { frame: hit_f, sound: "sorceress_fireball_impact_1", offset: land });

                let sdir = rand_dir(&mut seed);
                let sland = [land[0] + sdir[0] * 3.0, land[1] + sdir[1] * 3.0];
                spawns.push(SpawnItem {
                    frame: hit_f,
                    row: "mephistoflyingrockssmall",
                    offset: land,
                    dir: Some(sdir),
                    life_frames: Some(10),
                });
                spawns.push(SpawnItem {
                    frame: hit_f + 10,
                    row: "mephistoexplosionsmall",
                    offset: sland,
                    dir: None,
                    life_frames: None,
                });
                cues.push(Cue { frame: hit_f + 10, sound: "sorceress_firebolt_impact_1", offset: sland });
                rf += 20;
            }
        }
        BossDeathKind::Baal => {
            // `baalfx control` (Range 650): swirling vortex + three Baal spectral death heads + escaping spirits
            // + falling Worldstone ceiling debris.
            spawns.push(SpawnItem { frame: 10, row: "baalfx baal head appear", offset: [0.0; 2], dir: None, life_frames: Some(360) });
            spawns.push(SpawnItem { frame: 25, row: "baalfx baal head 1", offset: [-1.5, -1.0], dir: None, life_frames: Some(260) });
            spawns.push(SpawnItem { frame: 65, row: "baalfx baal head 2", offset: [1.8, -0.8], dir: None, life_frames: Some(260) });
            cues.push(Cue { frame: 65, sound: "baal_deathhead_2", offset: [1.8, -0.8] });
            spawns.push(SpawnItem { frame: 105, row: "baalfx baal head 3", offset: [0.0, 1.8], dir: None, life_frames: Some(260) });
            cues.push(Cue { frame: 105, sound: "baal_deathhead_3", offset: [0.0, 1.8] });

            // Fleeing spirits (`baalfx spirit 1`, Vel 10, TravelSound `quest_hellforge_soul_1`).
            let mut sf = 35u32;
            while sf <= 355 {
                let dir = rand_dir(&mut seed);
                spawns.push(SpawnItem {
                    frame: sf,
                    row: "baalfx spirit 1",
                    offset: [0.0; 2],
                    dir: Some(dir),
                    life_frames: Some(90),
                });
                if sf % 70 == 35 {
                    cues.push(Cue { frame: sf, sound: "quest_hellforge_soul_1", offset: [0.0; 2] });
                }
                sf += 35;
            }

            // Falling Worldstone debris (`baalfx tyreal debris 1..3` -> `baalfx tyreal debris break`).
            const DEBRIS: [&str; 3] = [
                "baalfx tyreal debris 1",
                "baalfx tyreal debris 2",
                "baalfx tyreal debris 3",
            ];
            let mut df = 90u32;
            while df <= 450 {
                let off = rand_disc(&mut seed, 16);
                let row = DEBRIS[seed.rand(3) as usize];
                spawns.push(SpawnItem { frame: df, row, offset: off, dir: None, life_frames: Some(20) });
                let hit = df + 18;
                spawns.push(SpawnItem {
                    frame: hit,
                    row: "baalfx tyreal debris break",
                    offset: off,
                    dir: None,
                    life_frames: Some(60),
                });
                cues.push(Cue { frame: hit, sound: "andariel_rock_1", offset: off });
                df += 24;
            }
        }
        BossDeathKind::Shenk => {
            // `overseercontrol` (Range 500): Act V Bloody Foothills catapult bombardment around Shenk's death point.
            let mut f = 18u32;
            while f <= 420 {
                let count = if (80..=260).contains(&f) { 2 } else { 1 };
                for _ in 0..count {
                    let off = rand_disc(&mut seed, 18);
                    match seed.rand(5) {
                        0 => {
                            spawns.push(SpawnItem { frame: f, row: "catapult meteor ball", offset: off, dir: None, life_frames: Some(16) });
                            let hit = f + 14;
                            spawns.push(SpawnItem { frame: hit, row: "catapult meteor fire", offset: off, dir: None, life_frames: Some(75) });
                            cues.push(Cue { frame: hit, sound: "sorceress_fireball_impact_1", offset: off });
                        }
                        1 => {
                            spawns.push(SpawnItem { frame: f, row: "catapult spike ball", offset: off, dir: None, life_frames: Some(16) });
                            let hit = f + 14;
                            spawns.push(SpawnItem { frame: hit, row: "catapult spike explosion", offset: off, dir: None, life_frames: Some(36) });
                            cues.push(Cue { frame: hit, sound: "sorceress_firebolt_impact_1", offset: off });
                        }
                        2 => {
                            spawns.push(SpawnItem { frame: f, row: "catapult cold ball", offset: off, dir: None, life_frames: Some(16) });
                            let hit = f + 14;
                            spawns.push(SpawnItem { frame: hit, row: "catapult cold explosion", offset: off, dir: None, life_frames: Some(18) });
                            cues.push(Cue { frame: hit, sound: "sorceress_iceblast_impact_1", offset: off });
                        }
                        3 => {
                            spawns.push(SpawnItem { frame: f, row: "catapult plague ball", offset: off, dir: None, life_frames: Some(16) });
                            let hit = f + 14;
                            spawns.push(SpawnItem { frame: hit, row: "catapult plague cloud", offset: off, dir: None, life_frames: Some(60) });
                            cues.push(Cue { frame: hit, sound: "sandmaggotmama_goo_1", offset: off });
                        }
                        _ => {
                            spawns.push(SpawnItem { frame: f, row: "catapultchargedball", offset: off, dir: None, life_frames: Some(16) });
                            let hit = f + 14;
                            for b in 0..4 {
                                let a = (b as f32) * std::f32::consts::FRAC_PI_2 + 0.4;
                                spawns.push(SpawnItem {
                                    frame: hit,
                                    row: "catapultchargedballbolt",
                                    offset: off,
                                    dir: Some([a.cos(), a.sin()]),
                                    life_frames: Some(20),
                                });
                            }
                            cues.push(Cue { frame: hit, sound: "amazon_lightning_1", offset: off });
                        }
                    }
                }
                f += 20;
            }
        }
    }

    spawns.sort_by_key(|s| s.frame);
    cues.sort_by_key(|c| c.frame);
    DeathSchedule { spawns, cues, loop_cue }
}

pub fn seed_for(monster: u32) -> u32 {
    seed_of(monster)
}

fn build_plans(read: Read) -> Result<BTreeMap<String, MissilePlan>, String> {
    let rows = tsv_rows(&read(MISSILES_TXT)?);
    let map = json_of(read, MISSILES_JSON)?;
    let mut out = BTreeMap::new();
    for (i, &name) in ROWS.iter().enumerate() {
        let Some(m) = rows.iter().find(|r| r.get("Missile").is_some_and(|v| v.eq_ignore_ascii_case(name))) else {
            continue;
        };
        if let Ok(plan) = row_plan(read, &map, m, PACK_KEY_BASE + i as u32) {
            out.insert(name.to_ascii_lowercase(), plan);
        }
    }
    Ok(out)
}

/// Pack plans registered alongside `trap::pack_plans` so every boss death missile program is bound at start.
pub fn pack_plans(read: Read) -> Vec<(u32, Result<MissilePlan, String>)> {
    if !on() {
        return Vec::new();
    }
    match build_plans(read) {
        Ok(map) => map.into_values().map(|p| (p.skill, Ok(p))).collect(),
        Err(e) => vec![(PACK_KEY_BASE, Err(e))],
    }
}

struct Active {
    start: std::time::Instant,
    units: Vec<(f32, EffectUnit)>,
    next: usize,
}

static QUEUE: Mutex<Vec<BossDeath>> = Mutex::new(Vec::new());
static ACTIVE: Mutex<Vec<Active>> = Mutex::new(Vec::new());
static PLANS: Mutex<Option<Result<Arc<BTreeMap<String, MissilePlan>>, String>>> = Mutex::new(None);

pub fn push_death(d: BossDeath) {
    if on() {
        QUEUE.lock().unwrap_or_else(|e| e.into_inner()).push(d);
    }
}

pub fn reset() {
    QUEUE.lock().unwrap_or_else(|e| e.into_inner()).clear();
    ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

fn units_for(plans: &BTreeMap<String, MissilePlan>, origin: [f32; 3], d: &BossDeath, label: &str) -> Vec<(f32, EffectUnit)> {
    let at = |o: [f32; 2]| [origin[0] + o[0] * 2.0, origin[1], origin[2] + o[1] * 2.0];
    let sched = schedule(d.kind, d.seed);
    let mut out = Vec::with_capacity(sched.spawns.len());
    for s in &sched.spawns {
        let Some(plan) = plans.get(&s.row.to_ascii_lowercase()) else { continue };
        let mut u = fixed_unit(plan, at(s.offset), format!("{label} {}", s.row));
        if let Some(frames) = s.life_frames {
            let f = frames.max(1) as f32;
            u.life_s = f / CLASSIC_HZ;
            u.missile_frames = Some((f, CLASSIC_HZ));
        }
        if let Some(dir2) = s.dir {
            let dir3 = [dir2[0], 0.0, dir2[1]];
            let speed = if plan.speed_world_per_s > 0.0 { plan.speed_world_per_s } else { 16.0 };
            u.motion = Arc::new(Straight { dir: dir3, speed, range_s: u.life_s });
        }
        out.push((s.frame as f32 / CLASSIC_HZ, u));
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// Frame hook called alongside `andariel::frame`: builds due boss death schedules and spawns ready units.
pub fn frame(s: &mut super::super::ParticleStreamer, root_path: &std::path::Path, read: Read) {
    let deaths: Vec<BossDeath> = std::mem::take(&mut *QUEUE.lock().unwrap_or_else(|e| e.into_inner()));
    let mut active = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
    if deaths.is_empty() && active.is_empty() {
        return;
    }
    if !deaths.is_empty() {
        let plans = {
            let mut g = PLANS.lock().unwrap_or_else(|e| e.into_inner());
            g.get_or_insert_with(|| build_plans(read).map(Arc::new)).clone()
        };
        if let Ok(plans) = plans {
            for d in deaths {
                let Some(origin) = server_pose(d.monster) else { continue };
                let label = format!("boss {:?} {}", d.kind, d.monster);
                let units = units_for(&plans, origin, &d, &label);
                if !units.is_empty() {
                    active.push(Active { start: std::time::Instant::now(), units, next: 0 });
                }
            }
        }
    }
    for a in active.iter_mut() {
        let age = a.start.elapsed().as_secs_f32();
        while a.next < a.units.len() && a.units[a.next].0 <= age {
            let unit = a.units[a.next].1.clone();
            a.next += 1;
            if let Ok(fx) = crate::map_particles::cast::CastFx::equipment_fx(root_path, &s.catalogue, unit) {
                s.casts.push(fx);
            }
        }
    }
    active.retain(|a| a.next < a.units.len());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedules_are_deterministic_and_non_empty() {
        for kind in [
            BossDeathKind::BloodRaven,
            BossDeathKind::Duriel,
            BossDeathKind::Mephisto,
            BossDeathKind::Baal,
            BossDeathKind::Shenk,
        ] {
            let a = schedule(kind, seed_for(42));
            let b = schedule(kind, seed_for(42));
            assert_eq!(a, b, "{kind:?}");
            assert!(!a.spawns.is_empty(), "{kind:?} spawns");
            assert!(!a.cues.is_empty(), "{kind:?} cues");
            for s in &a.spawns {
                assert!(ROWS.contains(&s.row), "{kind:?} missing packed row {}", s.row);
            }
        }
        let br = schedule(BossDeathKind::BloodRaven, seed_for(1));
        assert!(br.spawns.iter().any(|s| s.row == "brdeathlightningbolt"));
        assert!(br.spawns.iter().any(|s| s.row == "brdeathspiritnu"));
        assert_eq!(br.loop_cue.map(|l| l.sound), Some("bloodraven_mist_loop"));

        let meph = schedule(BossDeathKind::Mephisto, seed_for(2));
        assert!(meph.spawns.iter().any(|s| s.row == "mephistoholebirth"));
        assert!(meph.spawns.iter().any(|s| s.row == "mephistofirewall"));
        assert!(meph.spawns.iter().any(|s| s.row == "mephistoexplosionbig"));

        let baal = schedule(BossDeathKind::Baal, seed_for(3));
        assert!(baal.spawns.iter().any(|s| s.row == "baalfx baal head appear"));
        assert!(baal.spawns.iter().any(|s| s.row == "baalfx baal head 1"));
        assert!(baal.spawns.iter().any(|s| s.row == "baalfx spirit 1"));

        let shenk = schedule(BossDeathKind::Shenk, seed_for(4));
        assert!(shenk.spawns.iter().any(|s| s.row == "catapult meteor ball"));
        assert!(shenk.cues.iter().any(|c| c.sound == "sorceress_firebolt_impact_1"));
        assert!(shenk.cues.iter().any(|c| c.sound == "sandmaggotmama_goo_1"));
    }

    #[test]
    fn duriel_rock_programs_match_case_insensitively() {
        assert!(is_duriel_rock_program("data/hd/vfx/particles/missiles/rock_large/Duriel_rock_large.particles"));
        assert!(is_duriel_rock_program("data/hd/vfx/particles/missiles/rock_small/Duriel_rock_small.particles"));
        assert!(!is_duriel_rock_program("data/hd/vfx/particles/missiles/fire_ball/fire_ball.particles"));
    }

    #[test]
    #[ignore = "reads the installed game files (D2R_GAME_FILES)"]
    fn installed_boss_death_rows_resolve_to_particles() {
        let game = d2r_assets::gamefiles::require();
        let read = |rel: &str| game.read(rel).map_err(|e| format!("{rel}: {}", e.0));
        let plans = build_plans(&read).expect("boss death plans");
        for &row in ROWS {
            assert!(plans.contains_key(&row.to_ascii_lowercase()), "missing installed boss death row {row}");
        }
    }

    #[test]
    #[ignore = "reads the installed game files (D2R_GAME_FILES)"]
    fn duriel_death_rocks_bind_albedo_and_simulate_cleanly() {
        use crate::map_particles::cast::{missile_pack_options, new_instance};
        use crate::prepared::packaging::{direct::DirectSession, EffectSpec, PackOptions};
        use d2r_particles::pvm::{InstanceConfig, SeedPolicy, SlotRule};
        let game = d2r_assets::gamefiles::require();
        let read = |rel: &str| game.read(rel).map_err(|e| format!("{rel}: {}", e.0));
        let plans = build_plans(&read).expect("boss death plans");
        let session = DirectSession::shared(std::path::Path::new(".")).expect("direct session");
        let base_opt = PackOptions {
            soft_all_records: true,
            painted_meshes: true,
            axial_quads: true,
            default_mesh_adapter: true,
            ..Default::default()
        };
        for row in ["durieldeathrock", "durieldeathdebris"] {
            let plan = plans.get(row).unwrap_or_else(|| panic!("missing plan for {row}"));
            let spec = EffectSpec {
                key: format!("test_{row}"),
                source: plan.program.clone(),
                frames: 1,
                sim: InstanceConfig {
                    seed: SeedPolicy::Native { root_word: 0 },
                    slot_rule: SlotRule::ReferenceAddsSlot,
                    ..Default::default()
                },
                soft_ps: true,
                atlas_screen_aligned: false,
                lit: true,
                withhold_capsule_quads: false,
            };
            let opt = missile_pack_options(&spec, plan, base_opt.clone());
            assert!(
                crate::map_particles::standard_body::routed(&spec.source),
                "{row}: must route through standard_body so falling rocks render as PBR StandardMaterial models"
            );
            assert!(opt.omit_standard_mesh, "{row}: omit_standard_mesh must be enabled when standard_body is routed");
            let eff = crate::prepared::packaging::direct::bind_direct_effect_in(&session, &spec, &opt, None, "cast")
                .unwrap_or_else(|e| panic!("bind_direct_effect_in failed for {row}: {}", e.0));
            let direct = eff.direct_pvm.as_ref().expect("direct_pvm");
            let bodies = crate::map_particles::standard_body::Bodies::find(
                &direct.program,
                |li, ri| direct.templates.iter().any(|t| t.convert.layer == li && t.convert.renderer == ri as u64),
                |p| game.contains(p),
            )
            .unwrap_or_else(|e| panic!("Bodies::find failed for {row}: {e}"))
            .unwrap_or_else(|| panic!("Bodies::find returned None for {row}"));
            assert_eq!(bodies.bodies.len(), 4, "{row}: expected 4 falling rock Standard bodies");
            let mut inst = new_instance(direct.program.clone(), spec.sim.clone())
                .unwrap_or_else(|e| panic!("new_instance failed for {row}: {}", e.0));
            let mut max_alive = 0usize;
            let mut max_poses = 0usize;
            for f in 0..40 {
                inst.tick_frame(1.0 / 60.0).unwrap_or_else(|e| panic!("{row} tick {f} failed: {}", e.0));
                let alive: usize = (0..inst.layer_count()).map(|l| inst.alive(l)).sum();
                max_alive = max_alive.max(alive);
                max_poses = max_poses.max(bodies.poses(&inst).len());
            }
            println!(
                "duriel {row}: particle_records={} bodies={} max_alive={max_alive} max_poses={max_poses}",
                eff.records.len(),
                bodies.bodies.len()
            );
            assert!(max_alive > 0, "{row}: expected live particles across 40 ticks");
            assert!(max_poses > 0, "{row}: expected live Standard rock model poses across 40 ticks");
        }
    }
}
