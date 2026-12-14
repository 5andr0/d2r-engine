//! Sorceress Blaze 46 in ordinary Play (CL1.skill-46). What already ran before this file and stays as it is: the
//! sorcfire castapi port (`map_particles/castapi/blaze.rs`): the caster overlay at the cast, the
//! trail ticker started at the run + cast release tick (runcast `UNITS_AT_RELEASE`) that births one
//! `blaze` flame at the caster's new integer cell after each cell change (PORT movement01 / walk-trail-bridge01), the
//! approved `vfx_ground_fire_firewall` flame program, and the hitend unit test of each stationary flame every
//! 25 Hz frame (no NextHit: a unit standing in it is hit every frame; per-frame fire damage from the skill table at
//! HOST POLICY `D2R_SKILL_LEVEL`, HitShift 4, monster `PER_FRAME_FIRE`). Missing before this file (the port
//! ran at skill level 1, AUTHORED, with no cost), added here:
//!
//! - release and mana (LEGACY D2MOO 2eef3a65 Skills.cpp 2495-2616 `SKILLS_ExecuteSkill`: srvdofunc 23 runs at the do
//!   frame; no `srvstfunc` and no `usemanaondo`, so the cost is consumed there): the cast waits for the Sorceress
//!   `SC` release point even from idle (`action_projectile_class`), checks the installed cost (mana 22,
//!   lvlmana 1, minmana 1, manashift 7: (22 + rank - 1) << 7, 2816/256 = 11 mana at rank 1, 5248/256 = 20.5
//!   at rank 20) before the state and pays it once after; a refused release leaves no new state and keeps a running
//!   one.
//! - self state (LEGACY SkillSor.cpp 622-664 `SKILLS_SrvDo023_Blaze_EnergyShield_SpiderLay` ->
//!   Skills.cpp 1287-1385 `SKILLS_ApplyStateEffect`): state `blaze` for `auralencalc` dm12 at the rank (Param1 50,
//!   Param2 500: 117 frames at rank 1, 428 at rank 20; PORT wiki 046 formula01). There is one Blaze state per caster: a paid recast at the
//!   same level only moves its expiry to now + the new length, so the running trail ends and the new one carries on
//!   (the flames already burning keep their own life).
//! - ground fire (LEGACY SkillSor.cpp 669-710 `SKILLS_CreateBlazeMissile`, PlrModes.cpp 250-260
//!   `PLRMODE_UpdateMovement`): no flame while the caster stands in town (`DUNGEON_IsRoomInTown`; viewer: the town
//!   rectangles of the unit registry); the flame takes the state's skill level.
//! - flame lifetime: missiles.txt Range `90 + (lvl * 25)` at the rank (115 frames at rank 1, 590 at rank 20; PORT
//!   wiki 046 flame-lifecycle02 / server-lifetime01), drawn life and unit test alike.
//! - velocity (LEGACY SrvDo023 `SKILLS_ApplyPassiveStatsToStatList`: passivestat1 `velocitypercent`, passivecalc1
//!   ln34 = Param3 2 + (rank - 1) x Param4 2 = 40 % at rank 20, on the state's stat list; d2common Units.cpp
//!   1739-1765 `UNITS_UpdateRunWalkAnimRateAndVelocity`: velocity = (100 + run bonus + velocitypercent) % of the walk
//!   velocity): while the state lasts the hero moves at its walk / run speed plus walk velocity x pct / 100. Walk:
//!   PORT wiki 046 velocity01 / attachment02 (native merged 100 + 2 x rank on the Sorceress walk velocity, raw path
//!   velocity 1536 -> 2150 at rank 20); run: LEGACY (the run temp stat adds 100 x run / walk - 100).
//!
//! Gaps: the walk / run clip rate does not follow the velocity (UNITS_SetAnimationSpeed, not applied); the owner
//! guard of `MISSMODE_SrvHit08_Blaze` (the caster in its own Blaze state is not damaged) has no viewer case (the
//! player is not a flame target); the `SrvDmg03` soft-hit roll (dParam1 19/128) gives no get-hit mode on the viewer
//! monsters (no GetHit row flag: unchanged); damage synergy `EDmgSymPerCalc` (Warmth blvl x Param8 6 %) 0 under HOST
//! POLICY; `interrupt` 1 UNSUPPORTED; a class switch of the hero slot during the state keeps the trail (the velocity
//! needs Blaze in the slot's skill list). D2R native reading of SrvDo023: none yet, the rules are LEGACY on the
//! installed D2R rows.
//!
//! `D2R_BLAZE_ACTION46=0` restores the port as it was (level 1, no charge, recasts stack); `D2R_BLAZE_SPEED46=0`
//! keeps the walk speed.
use super::transformed_melee::ManaCost;
use super::{int, Read};
use crate::map_particles::castapi::blaze::dm12;
use crate::map_particles::castapi::firewall::range_expr;
use d2r_game::missile_collision::MissileRow;
use d2r_game::skills::Tsv;
use std::collections::BTreeMap;
use std::sync::{Mutex, RwLock};

pub(crate) const ID: u32 = 46;
const NAME: &str = "Blaze";
pub(crate) const MISSILE: &str = "blaze";
pub(crate) const OFF_ENV: &str = "D2R_BLAZE_ACTION46";
pub(crate) const SPEED_ENV: &str = "D2R_BLAZE_SPEED46";
const HZ: f64 = 25.0;

struct Source {
    mana: ManaCost,
    /// dm12 Param1 / Param2.
    len: [i32; 2],
    /// missiles.txt Range expression of the flame.
    range: String,
    /// ln34 Param3 / Param4.
    velocity: [i32; 2],
}

static SOURCE: RwLock<Option<Source>> = RwLock::new(None);

/// The caster's one Blaze state: the generation of the paid release that holds it and its expiry (cast clock s).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Live {
    generation: u64,
    until_s: f64,
}

static LIVE: Mutex<(u64, Option<Live>)> = Mutex::new((0, None));

type Row = BTreeMap<String, String>;

/// Validate the installed Blaze rows; `publish` makes the result the live source.
pub(super) fn install(read: Read, skill: &Row, publish: bool) -> Result<(), String> {
    let source = read_missile(read).and_then(|(row, range)| read_source(skill, &row, &range));
    if publish {
        let mut live = SOURCE.write().map_err(|_| "Blaze source lock poisoned")?;
        *live = None;
        return source.map(|source| *live = Some(source));
    }
    source.map(|_| ())
}

fn read_missile(read: Read) -> Result<(MissileRow, String), String> {
    let missiles = Tsv::parse(&read(super::cast::MISSILES_TXT)?);
    let row = MissileRow::find(&missiles, MISSILE).ok_or("Blaze missile missing")?;
    let range = missiles.rows.iter().find(|r| missiles.get(r, "Missile") == MISSILE).map(|r| missiles.get(r, "Range").to_owned()).unwrap_or_default();
    Ok((row, range))
}

fn read_source(skill: &Row, missile: &MissileRow, range: &str) -> Result<Source, String> {
    let text = |key: &str| skill.get(key).map(|value| value.trim().trim_matches('"')).unwrap_or("");
    if int(skill, "*Id") != Some(ID as i32) {
        return Err("unsupported Blaze *Id".into());
    }
    for (key, value) in [
        ("skill", NAME), ("charclass", "sor"), ("anim", "SC"), ("srvdofunc", "23"), ("srvmissilea", MISSILE),
        ("aurastate", "blaze"), ("auralencalc", "dm12"), ("passivestat1", "velocitypercent"), ("passivecalc1", "ln34"), ("EType", "fire"),
    ] {
        if text(key) != value {
            return Err(format!("unsupported Blaze {key}"));
        }
    }
    // The do-frame charge (no start function, no usemanaondo); state stats and events this file does not model.
    for key in ["srvstfunc", "usemanaondo", "aurastat1", "auraevent1", "passivestat2"] {
        if !matches!(text(key), "" | "0") {
            return Err(format!("Blaze {key} is not supported"));
        }
    }
    if !matches_row(missile) {
        return Err("Blaze missile callbacks or contact rule differ from the supported source".into());
    }
    range_expr(range, 1).map_err(|e| format!("Blaze flame {e}"))?;
    let p = |n: usize| int(skill, &format!("Param{n}")).unwrap_or(0);
    Ok(Source { mana: ManaCost::parse(skill)?, len: [p(1), p(2)], range: range.to_owned(), velocity: [p(3), p(4)] })
}

/// The supported installed `blaze` row: a stationary ground fire (`SrvDo05`) with the owner guard `SrvHit08` and the
/// soft-hit roll `SrvDmg03`, generic unit contacts every frame (no NextHit, no CollideKill).
pub(crate) fn matches_row(row: &MissileRow) -> bool {
    row.id == 67
        && row.name == MISSILE
        && row.skill == NAME
        && (row.srv_do_func, row.srv_hit_func, row.srv_dmg_func) == (5, 8, 3)
        && row.collide_type == 3
        && !row.collide_kill
        && !row.next_hit
        && row.vel == 0
}

pub(crate) fn installed() -> bool {
    SOURCE.read().is_ok_and(|source| source.is_some())
}

/// The release charge, rank state, flame life and single state are on (installed rows, no off switch).
pub(crate) fn on() -> bool {
    installed() && std::env::var(OFF_ENV).map_or(true, |value| value.trim() != "0")
}

fn rank() -> i32 {
    crate::map_monsters::skill_level().0.max(1)
}

/// The installed cast charge in 1/256 mana at the active skill rank.
pub(crate) fn release_cost256() -> Result<i32, &'static str> {
    let source = SOURCE.read().map_err(|_| "Blaze source lock poisoned")?;
    Ok(source.as_ref().ok_or("Blaze source unavailable")?.mana.cost256(rank()))
}

fn state_frames(s: &Source, rank: i32) -> i32 {
    dm12(rank, s.len[0], s.len[1])
}

fn flame_frames(s: &Source, rank: i32) -> i32 {
    range_expr(&s.range, rank).unwrap_or(0).max(1)
}

fn velocity_pct(s: &Source, rank: i32) -> i32 {
    s.velocity[0] + (rank - 1) * s.velocity[1]
}

/// One paid Blaze release, as the trail ticker takes it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Begun {
    pub generation: u64,
    /// The state length in 25 Hz frames (dm12 at the rank).
    pub state_frames: i32,
    /// The flame life in 25 Hz frames (Range at the rank).
    pub flame_frames: i32,
}

/// The state of this release replaces the caster's
/// running one (SKILLS_ApplyStateEffect: one state, expiry now + length). `now_s` = the cast clock. None when off.
pub(crate) fn begin_state(now_s: f64) -> Option<Begun> {
    if !on() {
        return None;
    }
    let source = SOURCE.read().ok()?;
    let s = source.as_ref()?;
    let rank = rank();
    let state = state_frames(s, rank);
    let mut live = LIVE.lock().ok()?;
    live.0 += 1;
    let generation = live.0;
    live.1 = Some(Live { generation, until_s: now_s + f64::from(state) / HZ });
    Some(Begun { generation, state_frames: state, flame_frames: flame_frames(s, rank) })
}

/// Whether the trail of `generation` still holds the caster's state (a later paid recast took it).
pub(crate) fn current(generation: u64) -> bool {
    LIVE.lock().is_ok_and(|live| live.1.is_some_and(|l| l.generation == generation))
}

/// The trail of `generation` reached the state's end.
pub(crate) fn end_state(generation: u64) {
    if let Ok(mut live) = LIVE.lock() {
        if live.1.is_some_and(|l| l.generation == generation) {
            live.1 = None;
        }
    }
}

/// No flame while the caster stands in town (SKILLS_CreateBlazeMissile `DUNGEON_IsRoomInTown`).
/// Takes the unit registry lock (call outside `with_units`).
pub(crate) fn caster_in_town(pos: [f32; 3]) -> bool {
    crate::map_units::with_units(|reg| crate::corpse::in_town(reg, pos))
}

/// The Blaze state's `velocitypercent` while it lasts on the cast clock
/// (0 when off, `D2R_BLAZE_SPEED46=0`, no state or no clock).
pub fn velocity_percent() -> i32 {
    if !on() || std::env::var(SPEED_ENV).is_ok_and(|value| value.trim() == "0") {
        return 0;
    }
    let Some(live) = LIVE.lock().ok().and_then(|live| live.1) else { return 0 };
    let now = crate::map_particles::cast::clock(f64::NAN);
    if !(now < live.until_s) {
        return 0;
    }
    SOURCE.read().ok().and_then(|s| s.as_ref().map(|s| velocity_pct(s, rank()))).unwrap_or(0)
}

/// The hero speed with the state's `velocitypercent`: `base` (walk or run velocity) + walk velocity x pct / 100.
pub fn with_velocity_percent(base: f32, walk: f32, pct: i32) -> f32 {
    base + walk * pct as f32 / 100.0
}

/// The console receipt of the install line.
pub(crate) fn receipt() -> String {
    let Ok(source) = SOURCE.read() else { return "values WITHHELD (source lock poisoned)".into() };
    let Some(s) = source.as_ref() else { return "values WITHHELD (source unavailable)".into() };
    let rank = rank();
    format!(
        "rank {rank} (HOST POLICY D2R_SKILL_LEVEL): state at the SC release (LEGACY SrvDo023 at the do frame); mana {}/256 checked at the release and paid once (LEGACY ExecuteSkill: no srvstfunc); state {} frames (dm12), one per caster (a paid recast refreshes it, ApplyStateEffect); flames {} frames (Range), none in town; velocitypercent +{} % while the state lasts ({}=0 off; clip rate unchanged); damage synergy 0 (HOST POLICY); interrupt UNSUPPORTED",
        s.mana.cost256(rank), state_frames(s, rank), flame_frames(s, rank), velocity_pct(s, rank), SPEED_ENV
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(pairs: &[(&str, &str)]) -> Row {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    /// The installed Blaze columns (skills.txt row 46) the file evaluates.
    fn fixture() -> Row {
        row(&[
            ("skill", "Blaze"), ("*Id", "46"), ("charclass", "sor"), ("srvdofunc", "23"), ("srvmissilea", "blaze"), ("srvmissileb", "blaze"),
            ("srvmissilec", "blaze"), ("aurastate", "blaze"), ("auralencalc", "dm12"), ("passivestat1", "velocitypercent"), ("passivecalc1", "ln34"),
            ("anim", "SC"), ("minmana", "1"), ("manashift", "7"), ("mana", "22"), ("lvlmana", "1"), ("interrupt", "1"), ("Param1", "50"),
            ("Param2", "500"), ("Param3", "2"), ("Param4", "2"), ("Param8", "6"), ("HitShift", "4"), ("EType", "fire"), ("EMin", "4"), ("EMax", "8"),
            ("EDmgSymPerCalc", "skill('Warmth'.blvl)*par8"),
        ])
    }

    /// The installed `blaze` columns the contact rule needs.
    fn missile() -> MissileRow {
        MissileRow { name: MISSILE.into(), id: 67, collide_type: 3, size: 1, srv_do_func: 5, clt_do_func: 5, srv_hit_func: 8, srv_dmg_func: 3, d_param1: 19, skill: NAME.into(), ..Default::default() }
    }

    const RANGE: &str = "90 +  (lvl *  25)";

    #[test]
    fn rank_cost_state_flame_and_velocity() {
        let s = read_source(&fixture(), &missile(), RANGE).unwrap();
        for (rank, cost256, state, flame, pct) in [(1, 2816, 117, 115, 2), (2, 2944, 171, 140, 4), (20, 5248, 428, 590, 40)] {
            assert_eq!((s.mana.cost256(rank), state_frames(&s, rank), flame_frames(&s, rank), velocity_pct(&s, rank)), (cost256, state, flame, pct), "rank {rank}");
        }
        // Sorceress walk 6 / run 9 at +40 %: (100 + 50 + 40) % of 6 = 11.4 running, 8.4 walking.
        assert!((with_velocity_percent(9.0, 6.0, 40) - 11.4).abs() < 1e-5);
        assert!((with_velocity_percent(6.0, 6.0, 40) - 8.4).abs() < 1e-5);
    }

    #[test]
    fn row_refusals() {
        let skill = fixture();
        for (key, value) in [("srvdofunc", "24"), ("srvstfunc", "1"), ("usemanaondo", "1"), ("aurastate", "x"), ("auralencalc", "dm34"), ("passivecalc1", "ln12"), ("passivestat2", "x"), ("auraevent1", "x"), ("anim", "SQ"), ("*Id", "47")] {
            let mut bad = skill.clone();
            bad.insert(key.into(), value.into());
            assert!(read_source(&bad, &missile(), RANGE).is_err(), "{key} {value}");
        }
        let mut repeating = missile();
        repeating.next_hit = true;
        assert!(read_source(&skill, &repeating, RANGE).is_err(), "NextHit would skip frames");
        assert!(read_source(&skill, &missile(), "lvl*3").is_err(), "unported Range");
    }

    #[test]
    fn recast_replaces_the_one_state() {
        let mut live = LIVE.lock().unwrap();
        let take = |live: &mut (u64, Option<Live>), now: f64| {
            live.0 += 1;
            live.1 = Some(Live { generation: live.0, until_s: now + 4.0 });
            live.0
        };
        let a = take(&mut live, 10.0);
        let b = take(&mut live, 11.0);
        assert!(live.1.is_some_and(|l| l.generation == b && l.until_s == 15.0) && a != b);
        drop(live);
        assert!(!current(a) && current(b));
        end_state(a);
        assert!(current(b), "the old trail's end leaves the new state");
        end_state(b);
        assert!(!current(b));
    }

    /// The installed rows: cost 5248/256, state 428, flames 590 and +40 % at rank 20.
    #[test]
    fn installed_blaze_rows() {
        let game = d2r_assets::gamefiles::require();
        let excel = |name: &str| game.read(&format!("data/global/excel/{name}")).unwrap_or_else(|e| panic!("{name}: {}", e.0));
        let (skills, missiles) = (excel("skills.txt"), excel("missiles.txt"));
        let skills = crate::map_particles::cast::tsv_rows(&skills);
        let skill = skills.iter().find(|r| int(r, "*Id") == Some(ID as i32)).expect("skills.txt row 46");
        let read = |_: &str| -> Result<Vec<u8>, String> { Ok(missiles.clone()) };
        let (missile, range) = read_missile(&read).unwrap();
        let s = read_source(skill, &missile, &range).unwrap();
        assert_eq!((s.mana.cost256(20), state_frames(&s, 20), flame_frames(&s, 20), velocity_pct(&s, 20)), (5248, 428, 590, 40));
    }
}
